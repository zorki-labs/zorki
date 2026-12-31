#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) mod baseline;

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{self, PathBuf};

use zorki_core::{MAX_INPUT_BYTES, inventory::InputIssue};

use super::configuration::Configuration;
use super::locations::{Overrides, RootOverride, SkillGroup, SkillScope};
use super::registry::{CONFIGURATIONS, skill_groups};
use super::shared::{MAX_ENTRIES, MAX_TOTAL_BYTES};
use crate::local_fs::ReadBudget;

#[derive(Clone, Copy)]
pub(crate) enum RequestedEvidence {
    Configurations,
    Inventory,
    Review,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    Baseline,
}

impl RequestedEvidence {
    pub(super) fn baseline(self) -> bool {
        match self {
            Self::Configurations | Self::Inventory | Self::Review => false,
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            Self::Baseline => true,
        }
    }
}

pub(super) struct ProjectPlan {
    pub(super) path: Result<PathBuf, InputIssue>,
    pub(super) explicit: bool,
    pub(super) skills: Vec<&'static SkillGroup>,
    pub(super) lock_file: &'static str,
}

struct Limits {
    entries: usize,
    bytes: usize,
}

/// The selected sources and evidence for one invocation, before opening any input.
pub(crate) struct DiscoveryPlan {
    pub(super) evidence: RequestedEvidence,
    pub(super) home: Option<PathBuf>,
    pub(crate) overrides: Overrides,
    pub(super) override_roots: Vec<RootOverride>,
    pub(super) configurations: &'static [Configuration],
    pub(super) user_skills: Vec<&'static SkillGroup>,
    pub(super) project: Option<ProjectPlan>,
    limits: Limits,
}

/// A Skill review selection including its optional package reads.
pub(crate) struct ReviewPlan {
    pub(super) discovery: DiscoveryPlan,
    pub(super) packages: bool,
}

impl ReviewPlan {
    pub(crate) fn for_cli(project: Option<PathBuf>, user_only: bool, packages: bool) -> Self {
        Self {
            discovery: DiscoveryPlan::for_cli(project, user_only, RequestedEvidence::Review),
            packages,
        }
    }
}

impl DiscoveryPlan {
    pub(crate) fn for_cli(
        project: Option<PathBuf>,
        user_only: bool,
        evidence: RequestedEvidence,
    ) -> Self {
        Self::new(std::env::home_dir(), project, user_only, evidence)
    }

    pub(crate) fn new(
        home: Option<PathBuf>,
        project: Option<PathBuf>,
        user_only: bool,
        evidence: RequestedEvidence,
    ) -> Self {
        Self::build(home, project, user_only, evidence, RootOverride::value)
    }

    pub(super) fn build(
        home: Option<PathBuf>,
        project: Option<PathBuf>,
        user_only: bool,
        evidence: RequestedEvidence,
        read_override: impl FnMut(RootOverride) -> Option<OsString>,
    ) -> Self {
        let config_only = matches!(evidence, RequestedEvidence::Configurations);
        let configurations: &[_] = if matches!(evidence, RequestedEvidence::Review) {
            &[]
        } else {
            &CONFIGURATIONS
        };
        let user_skills: Vec<_> = if config_only {
            Vec::new()
        } else {
            skill_groups().collect()
        };
        let project = (!config_only && !user_only).then(|| ProjectPlan {
            explicit: project.is_some(),
            path: project
                .map_or_else(std::env::current_dir, path::absolute)
                .map_err(|_| InputIssue::Unavailable),
            skills: user_skills
                .iter()
                .copied()
                .filter(|group| matches!(group.scope, SkillScope::UserAndProject))
                .collect(),
            lock_file: "skills-lock.json",
        });
        let mut seen = BTreeSet::new();
        let override_roots: Vec<_> = configurations
            .iter()
            .filter_map(|config| config.root.override_root())
            .chain(
                user_skills
                    .iter()
                    .filter_map(|group| group.scope.override_root()),
            )
            .filter(|root| seen.insert(root.variable))
            .collect();
        let overrides = Overrides::capture(&override_roots, read_override);
        let limits = if config_only {
            Limits {
                entries: 0,
                bytes: configurations.len() * (MAX_INPUT_BYTES + 1),
            }
        } else {
            Limits {
                entries: MAX_ENTRIES,
                bytes: MAX_TOTAL_BYTES,
            }
        };
        Self {
            evidence,
            home,
            overrides,
            override_roots,
            configurations,
            user_skills,
            project,
            limits,
        }
    }

    pub(super) fn budget(&self) -> ReadBudget {
        ReadBudget::new(self.limits.entries, self.limits.bytes)
    }
}

#[cfg(test)]
mod tests {
    use zorki_core::inventory::SourceKind;
    use zorki_core::mcp::Format;

    use super::*;

    #[test]
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn comparison_labels_reuse_captured_overrides_for_current_and_old_sources() {
        use std::cell::Cell;

        use zorki_core::environment::{Baseline, BaselineProfile, BaselineSession, Salt, ScopeKey};
        use zorki_core::inventory::{
            ProjectScope, Scope, SkillLocation, SourceId, build_inventory,
        };

        use crate::output::plain::environment::render_changes;

        let nested = SourceId::fixed(Scope::User, SourceKind::CodexSystem);
        let old_only = SourceId::anchored(
            Scope::User,
            SourceKind::CodexHome,
            "plugins/staged\u{202e}/skills".parse().unwrap(),
        );
        let observe = |sources: &[&SourceId]| {
            let locations = sources
                .iter()
                .map(|&source| SkillLocation {
                    source: source.clone(),
                    label: "/synthetic-private-label".into(),
                    status: Ok(()),
                    notices: Vec::new(),
                    skills: Vec::new(),
                })
                .collect();
            let inventory = build_inventory(Vec::new(), ProjectScope::UserOnly, locations, None);
            BaselineSession::new(BaselineProfile::Environment, Salt::new([41; 32]))
                .finish(inventory, Vec::new())
        };
        let baseline = Baseline::new(
            ScopeKey::derive(&[b"label-test"]),
            0,
            observe(&[&nested, &old_only]),
        )
        .unwrap();
        let current = observe(&[&nested]);
        let changes = baseline.compare(&current).unwrap();
        let reads = Cell::new(0);
        for customized in [false, true] {
            let plan = DiscoveryPlan::build(
                Some(std::env::temp_dir()),
                None,
                true,
                RequestedEvidence::Baseline,
                |root| {
                    reads.set(reads.get() + 1);
                    assert_eq!(root.variable, "CODEX_HOME");
                    customized.then(|| "/synthetic-private-override".into())
                },
            );
            let render = || {
                let mut out = Vec::new();
                render_changes(
                    &mut out,
                    "User only",
                    &baseline,
                    &changes,
                    plan.skill_labels(),
                    true,
                )
                .unwrap();
                String::from_utf8(out).unwrap()
            };
            let output = render();
            assert_eq!(output, render());
            let prefix = if customized {
                "$CODEX_HOME"
            } else {
                "~/.codex"
            };
            let flat = output.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(flat.contains(&format!("{prefix}/skills/.system · present → present")));
            assert!(flat.contains(&format!(r"{prefix}/plugins/staged\u{{202e}}/skills · Source was not checked in the current scan")));
            assert!(!output.contains("\u{202e}"));
            assert!(!output.contains("synthetic-private"));
            assert_eq!(reads.get(), if customized { 2 } else { 1 });
        }
    }

    #[test]
    fn plan_selects_sources_by_scope_and_requested_evidence() {
        let home = PathBuf::from(if cfg!(windows) {
            r"C:\zorki-synthetic-plan-home"
        } else {
            "/zorki-synthetic-plan-home"
        });
        let project = home.join("project");
        let inventory = DiscoveryPlan::build(
            Some(home.clone()),
            Some(project.clone()),
            false,
            RequestedEvidence::Inventory,
            |_| None,
        );
        let kinds: Vec<_> = inventory
            .user_skills
            .iter()
            .flat_map(|group| {
                std::iter::once(group.kind).chain(group.nested.iter().map(|child| child.kind))
            })
            .collect();
        assert_eq!(
            kinds,
            [
                SourceKind::Shared,
                SourceKind::ClaudeCode,
                SourceKind::Cursor,
                SourceKind::CodexHome,
                SourceKind::CodexSystem,
            ],
        );
        let selected = inventory.project.as_ref().unwrap();
        assert!(selected.explicit);
        assert_eq!(selected.path.as_ref().unwrap(), &project);
        assert_eq!(selected.lock_file, "skills-lock.json");
        assert!(
            selected
                .skills
                .iter()
                .all(|group| matches!(group.scope, SkillScope::UserAndProject))
        );
        assert_eq!(selected.skills.len(), 3);
        assert_eq!(inventory.configurations.len(), 3);
        assert!(inventory.budget().charge_entries(MAX_ENTRIES).is_ok());
        assert_eq!(
            inventory.budget().charge_entries(MAX_ENTRIES + 1),
            Err(InputIssue::EntryLimit)
        );

        let review = DiscoveryPlan::build(
            Some(home.clone()),
            None,
            true,
            RequestedEvidence::Review,
            |_| None,
        );
        assert!(review.project.is_none());
        assert!(review.configurations.is_empty());
        assert!(matches!(review.evidence, RequestedEvidence::Review));
        assert_eq!(review.user_skills.len(), inventory.user_skills.len());

        let mut overrides_read = Vec::new();
        let configs = DiscoveryPlan::build(
            Some(home),
            Some(project.clone()),
            false,
            RequestedEvidence::Configurations,
            |root| {
                overrides_read.push(root.variable);
                Some(project.clone().into_os_string())
            },
        );
        assert!(configs.project.is_none());
        assert!(configs.user_skills.is_empty());
        assert_eq!(
            configs
                .configurations
                .iter()
                .map(|config| config.format)
                .collect::<Vec<_>>(),
            [
                Format::CodexToml,
                Format::CursorJson,
                Format::ClaudeCodeJson
            ],
        );
        assert_eq!(overrides_read, ["CODEX_HOME"]);
        assert_eq!(
            configs.budget().charge_entries(1),
            Err(InputIssue::EntryLimit)
        );
    }
}
