use std::path::PathBuf;
use std::process::ExitCode;

use crate::terminal::Console;

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod local;
#[cfg(any(test, not(any(target_os = "linux", target_os = "macos"))))]
mod unsupported;

#[cfg(any(target_os = "linux", target_os = "macos"))]
use local as backend;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
use unsupported as backend;

#[derive(Clone, Copy)]
pub(crate) enum Action {
    Save { replace: bool },
    Delete,
    Changes { verbose: bool },
}

pub(crate) fn run(
    action: Action,
    project: Option<PathBuf>,
    user_only: bool,
    packages: bool,
    console: Console,
) -> ExitCode {
    match backend::run(action, project, user_only, packages, console) {
        Ok(code) => code,
        Err(error) => {
            console.error(error);
            ExitCode::FAILURE
        }
    }
}
