use std::ffi::OsStr;
use std::io::Write;
use std::path::{self, Component, Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use zorki_core::coverage::Coverage;
use zorki_core::environment::{Baseline, BaselineProfile, BaselineSession, Salt, ScopeKey};

use super::Action;
use crate::discovery::{BaselinePlan, CODEX_HOME_ROOT};
use crate::output::plain::environment::{render_changes, render_gaps, scope_label};
use crate::state::{StateError, Store};
use crate::terminal::{Console, Phase};
use crate::{discovery, print_text};

struct Selection {
    plan: BaselinePlan,
    exclude_project: bool,
    store: PathBuf,
    key: ScopeKey,
    label: &'static str,
}

impl Selection {
    fn resolve(
        project: Option<PathBuf>,
        user_only: bool,
        profile: BaselineProfile,
    ) -> Result<Self, StateError> {
        let plan = BaselinePlan::for_cli(project, user_only, profile);
        let discovery = plan.discovery();
        let home = scope_path(discovery.home_path().ok_or(StateError::PathUnavailable)?)?;
        let project_key = discovery.project_path().map(scope_path).transpose()?;
        if !user_only && project_key.is_none() {
            return Err(StateError::PathUnavailable);
        }
        let store = state_path(&home)?;
        if let Some(project) = &project_key
            && project != &home
            && store.starts_with(project)
        {
            return Err(StateError::InsideProject);
        }
        let key = scope_key_v1(
            &home,
            discovery.overrides.get(CODEX_HOME_ROOT),
            project_key.as_deref(),
            plan.profile(),
        )?;
        Ok(Self {
            exclude_project: project_key.as_ref().is_some_and(|path| path != &home),
            plan,
            store,
            key,
            label: scope_label(user_only),
        })
    }

    fn store(&self, create: bool) -> Result<Store, StateError> {
        self.open_store(create)?
            .ok_or(StateError::Missing(self.plan.profile()))
    }

    fn profile_label(&self) -> &'static str {
        match self.plan.profile() {
            BaselineProfile::Environment => "",
            BaselineProfile::Packages => "package ",
        }
    }

    fn open_store(&self, create: bool) -> Result<Option<Store>, StateError> {
        let excluded = self
            .plan
            .discovery()
            .project_path()
            .filter(|_| self.exclude_project);
        Store::open(&self.store, create, excluded, self.plan.profile())
    }
}

pub(super) fn run(
    action: Action,
    project: Option<PathBuf>,
    user_only: bool,
    packages: bool,
    console: Console,
) -> Result<ExitCode, StateError> {
    let profile = if packages {
        BaselineProfile::Packages
    } else {
        BaselineProfile::Environment
    };
    let selection = Selection::resolve(project, user_only, profile)?;
    match action {
        Action::Changes { verbose } => {
            let mut activity = console.start(Phase::OpenBaseline);
            let baseline = selection.store(false)?.load(selection.key)?;
            activity.advance(Phase::Discover, None);
            let current = discovery::environment(&selection.plan, baseline.session());
            activity.advance(Phase::Compare, Some(current.bodies_reviewed()));
            let changes = baseline.compare(&current)?;
            let elapsed = activity.finish(None);
            let output = print_text(console, ExitCode::SUCCESS, Some(elapsed), |out| {
                render_changes(
                    out,
                    selection.label,
                    &baseline,
                    &changes,
                    selection.plan.discovery().skill_labels(),
                    verbose,
                )
            });
            Ok(if changes.partial() {
                ExitCode::FAILURE
            } else {
                output
            })
        }
        Action::Save { replace } => save(&selection, replace, console),
        Action::Delete => {
            sync_warning(selection.store(false)?.delete(selection.key)?);
            Ok(print_text(console, ExitCode::SUCCESS, None, |out| {
                writeln!(
                    out,
                    "Removed {}baseline for {}.",
                    selection.profile_label(),
                    selection.label
                )
            }))
        }
    }
}

fn save(selection: &Selection, replace: bool, console: Console) -> Result<ExitCode, StateError> {
    match selection.open_store(false)? {
        Some(store) => store.check_target(selection.key, replace)?,
        None if replace => return Err(StateError::Missing(selection.plan.profile())),
        None => {}
    }
    let mut salt = [0; 32];
    getrandom::fill(&mut salt).map_err(|_| StateError::Randomness)?;
    let session = BaselineSession::new(selection.plan.profile(), Salt::new(salt));
    let (observed, elapsed) = console.measure(Phase::Discover, |_| {
        let observed = discovery::environment(&selection.plan, session);
        let count = Some(observed.bodies_reviewed());
        (observed, count)
    });
    let reviewed = observed.bodies_reviewed();
    if !observed.gaps().is_empty() {
        let _ = print_text(console, ExitCode::SUCCESS, None, |out| {
            out.coverage(Coverage::Partial, None)?;
            render_gaps(
                out,
                observed.gaps(),
                selection.plan.discovery().skill_labels(),
            )
        });
        return Err(zorki_core::environment::BaselineError::Partial.into());
    }
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| StateError::Clock)?
        .as_secs();
    let bytes = Baseline::new(selection.key, time, observed)?.encode()?;
    sync_warning(
        selection
            .store(true)?
            .commit(selection.key, replace, &bytes)?,
    );
    Ok(print_text(
        console,
        ExitCode::SUCCESS,
        Some(elapsed),
        |out| {
            writeln!(
                out,
                "Saved {}baseline for {} · {reviewed} Skill bodies reviewed.",
                selection.profile_label(),
                selection.label
            )
        },
    ))
}

fn sync_warning(synced: bool) {
    if !synced {
        eprintln!("zorki: State updated. Directory sync could not be confirmed.");
    }
}

// The existing v1 address has one override slot. New discovery roots are evidence.
fn scope_key_v1(
    home: &Path,
    codex_override: Option<&OsStr>,
    project: Option<&Path>,
    profile: BaselineProfile,
) -> Result<ScopeKey, StateError> {
    let codex = match codex_override {
        Some(path) if path.is_empty() => None,
        Some(path) => Some(path::absolute(path).map_err(|_| StateError::PathUnavailable)?),
        None => Some(home.join(".codex")),
    };
    let codex = codex.as_deref().map(scope_path).transpose()?;
    let parts: [&[u8]; 6] = [
        if project.is_some() {
            b"project"
        } else {
            b"user"
        },
        home.as_os_str().as_encoded_bytes(),
        if codex_override.is_some() {
            b"override"
        } else {
            b"default"
        },
        codex
            .as_ref()
            .map_or(&[], |path| path.as_os_str().as_encoded_bytes()),
        project.map_or(&[], |path| path.as_os_str().as_encoded_bytes()),
        b"packages",
    ];
    let count = if profile == BaselineProfile::Packages {
        6
    } else {
        5
    };
    Ok(ScopeKey::derive(&parts[..count]))
}

fn state_path(home: &Path) -> Result<PathBuf, StateError> {
    if let Some(path) = std::env::var_os("ZORKI_STATE_DIR") {
        let path = PathBuf::from(path);
        // Do not collapse parent components across a path the store would have rejected.
        if path
            .components()
            .any(|component| component == Component::ParentDir)
        {
            return Err(StateError::PathUnavailable);
        }
        return normalize(&path);
    }
    #[cfg(target_os = "macos")]
    return Ok(home.join("Library/Application Support/Zorki"));
    #[cfg(target_os = "linux")]
    {
        if let Some(path) = std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
        {
            if path
                .components()
                .any(|component| component == Component::ParentDir)
            {
                return Err(StateError::PathUnavailable);
            }
            return Ok(path.join("zorki"));
        }
        Ok(home.join(".local/state/zorki"))
    }
}

fn normalize(path: &Path) -> Result<PathBuf, StateError> {
    if !path.is_absolute() {
        return Err(StateError::PathUnavailable);
    }
    let mut normalized = PathBuf::from("/");
    for component in path.components() {
        match component {
            Component::RootDir => {}
            Component::Normal(component) => normalized.push(component),
            Component::ParentDir => {
                normalized.pop();
            }
            _ => return Err(StateError::PathUnavailable),
        }
    }
    Ok(normalized)
}

fn scope_path(path: &Path) -> Result<PathBuf, StateError> {
    let normalized = normalize(path)?;
    #[cfg(target_os = "macos")]
    {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        if let Ok(directory) = crate::local_fs::Directory::open(path)
            && let Ok(opened_path) = rustix::fs::getpath(directory)
        {
            return normalize(Path::new(OsStr::from_bytes(opened_path.as_bytes())));
        }
    }
    Ok(normalized)
}
