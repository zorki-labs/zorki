use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};

use zorki_core::inventory::{InputIssue, Scope, SourceKind};

use super::{plan::DiscoveryPlan, shared::safe_segment};
use crate::local_fs::Directory;

#[derive(Clone, Copy)]
pub(crate) struct RootOverride {
    pub(crate) variable: &'static str,
    pub(super) default_directory: &'static str,
}

impl RootOverride {
    pub(super) fn value(self) -> Option<OsString> {
        std::env::var_os(self.variable)
    }

    pub(crate) fn resolve(self, home: Option<&Path>, value: Option<&OsStr>) -> Option<PathBuf> {
        match value {
            Some(value) => (!value.is_empty()).then(|| PathBuf::from(value)),
            None => home.map(|path| path.join(self.default_directory)),
        }
    }
}

pub(crate) struct Overrides(BTreeMap<&'static str, OsString>);

impl Overrides {
    pub(super) fn capture(
        roots: &[RootOverride],
        mut read: impl FnMut(RootOverride) -> Option<OsString>,
    ) -> Self {
        Self(
            roots
                .iter()
                .filter_map(|&root| read(root).map(|value| (root.variable, value)))
                .collect(),
        )
    }

    pub(crate) fn get(&self, root: RootOverride) -> Option<&OsStr> {
        self.0.get(root.variable).map(OsString::as_os_str)
    }
}

#[derive(Clone, Copy)]
pub(super) enum SkillScope {
    UserAndProject,
    UserOverride(RootOverride),
}

impl SkillScope {
    pub(super) fn override_root(self) -> Option<RootOverride> {
        match self {
            Self::UserAndProject => None,
            Self::UserOverride(root) => Some(root),
        }
    }
}

pub(super) struct SkillGroup {
    pub(super) scope: SkillScope,
    pub(super) kind: SourceKind,
    pub(super) path: &'static str,
    pub(super) nested: &'static [SkillDirectory],
}

pub(super) struct SkillDirectory {
    pub(super) kind: SourceKind,
    pub(super) name: &'static str,
}

impl SkillGroup {
    pub(super) fn label(&self, scope: Scope, customized: bool) -> String {
        self.label_at(scope, customized, self.path)
    }

    pub(super) fn label_at(&self, scope: Scope, customized: bool, relative: &str) -> String {
        match self.scope {
            SkillScope::UserOverride(root) if customized => {
                format!("${}/{relative}", root.variable)
            }
            SkillScope::UserOverride(root) => {
                format!("~/{}/{relative}", root.default_directory)
            }
            SkillScope::UserAndProject if scope == Scope::User => format!("~/{relative}"),
            SkillScope::UserAndProject => relative.into(),
        }
    }

    fn user_label(&self, home: Option<&Path>, root: &UserRoot) -> String {
        if root.customized
            && let Some(prefix) = home
                .zip(root.path.as_deref())
                .and_then(|(home, path)| path.strip_prefix(home).ok())
                .and_then(relative_label)
        {
            let label = format!("{prefix}/{}", self.path);
            if label.len() <= 192 {
                return label;
            }
        }
        self.label(Scope::User, root.customized)
    }
}

struct UserRoot {
    customized: bool,
    path: Option<PathBuf>,
    dir: Result<Directory, InputIssue>,
}

// Share the opened roots between configuration and Skill collection.
pub(super) struct UserRoots {
    pub(super) home: Result<Directory, InputIssue>,
    overrides: BTreeMap<&'static str, UserRoot>,
}

impl UserRoots {
    pub(super) fn open(plan: &DiscoveryPlan) -> Self {
        let home = plan.home.as_deref();
        let environment = plan.evidence.baseline();
        let home_dir = open_root(home, environment);
        let overrides = plan
            .override_roots
            .iter()
            .map(|&root| {
                let value = plan.overrides.get(root);
                let customized = value.is_some();
                let path = value.and_then(|value| root.resolve(home, Some(value)));
                let dir = if customized {
                    open_root(path.as_deref(), environment)
                } else {
                    borrow(&home_dir).and_then(|home| open_relative(home, root.default_directory))
                };
                (
                    root.variable,
                    UserRoot {
                        customized,
                        path,
                        dir,
                    },
                )
            })
            .collect();
        Self {
            home: home_dir,
            overrides,
        }
    }

    pub(super) fn override_directory(
        &self,
        root: RootOverride,
    ) -> (bool, Result<&Directory, InputIssue>) {
        self.overrides
            .get(root.variable)
            .map_or((false, Err(InputIssue::Unavailable)), |root| {
                (root.customized, borrow(&root.dir))
            })
    }

    pub(super) fn skill_directory(
        &self,
        home: Option<&Path>,
        group: &SkillGroup,
    ) -> (String, Result<Directory, InputIssue>) {
        match group.scope {
            SkillScope::UserAndProject => (
                group.label(Scope::User, false),
                borrow(&self.home).and_then(|dir| open_relative(dir, group.path)),
            ),
            SkillScope::UserOverride(override_root) => {
                let Some(root) = self.overrides.get(override_root.variable) else {
                    return (
                        group.label(Scope::User, false),
                        Err(InputIssue::Unavailable),
                    );
                };
                let dir = borrow(&root.dir).and_then(|dir| open_relative(dir, group.path));
                (group.user_label(home, root), dir)
            }
        }
    }
}

pub(super) fn borrow(directory: &Result<Directory, InputIssue>) -> Result<&Directory, InputIssue> {
    directory.as_ref().map_err(|issue| *issue)
}

pub(super) fn open_relative(root: &Directory, path: &str) -> Result<Directory, InputIssue> {
    let mut segments = path.split('/');
    let first = segments.next().ok_or(InputIssue::Unavailable)?;
    segments.try_fold(root.child(OsStr::new(first))?, |directory, name| {
        directory.child(OsStr::new(name))
    })
}

fn open_root(path: Option<&Path>, environment: bool) -> Result<Directory, InputIssue> {
    match path
        .ok_or(InputIssue::Unavailable)
        .and_then(Directory::open)
    {
        Err(InputIssue::Missing) if environment => Err(InputIssue::Unavailable),
        dir => dir,
    }
}

fn relative_label(path: &Path) -> Option<String> {
    let mut label = "~".to_owned();
    for component in path.components() {
        let Component::Normal(segment) = component else {
            return None;
        };
        label.push('/');
        label.push_str(safe_segment(segment)?);
    }
    Some(label)
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests {
    use std::fs;

    use zorki_core::mcp::Format;

    use super::*;
    use crate::{discovery::configuration, local_fs::ReadBudget};

    #[test]
    fn mcp_read_uses_the_open_override_after_rename() {
        let home = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("zorki-discovery-rename-{}", std::process::id()));
        fs::create_dir(&home).unwrap();
        let codex = home.join("custom");
        fs::create_dir(&codex).unwrap();
        fs::write(
            codex.join("config.toml"),
            b"[mcp_servers.synthetic]\ncommand = 'SYNTHETIC_IGNORED'\n",
        )
        .unwrap();
        let plan = DiscoveryPlan::build(
            Some(home.clone()),
            None,
            true,
            super::super::RequestedEvidence::Baseline,
            |_| Some(codex.clone().into_os_string()),
        );
        let roots = UserRoots::open(&plan);

        fs::rename(&codex, home.join("renamed")).unwrap();
        let reports =
            configuration::collect(plan.configurations, &roots, &mut ReadBudget::new(0, 4096));
        fs::remove_dir_all(&home).unwrap();

        let codex = reports
            .into_iter()
            .find(|source| source.format == Format::CodexToml)
            .unwrap();
        assert!(
            codex
                .result
                .unwrap()
                .after()
                .servers
                .contains_key("synthetic")
        );
    }
}
