use std::path::PathBuf;
use std::process::ExitCode;

use super::{Action, Console};

pub(super) fn run(
    action: Action,
    _project: Option<PathBuf>,
    _user_only: bool,
    _packages: bool,
    _console: Console,
) -> Result<ExitCode, &'static str> {
    // All parsed actions reach the same platform refusal.
    match action {
        Action::Save { replace } => {
            let _ = replace;
        }
        Action::Changes { verbose } => {
            let _ = verbose;
        }
        Action::Delete => {}
    }
    Err("Local baseline storage is available on macOS and Linux.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_all_actions_and_profiles() {
        use clap::Parser;

        let console = Console::detect(&crate::Args::try_parse_from(["zorki"]).unwrap());
        for action in [
            Action::Save { replace: false },
            Action::Save { replace: true },
            Action::Delete,
            Action::Changes { verbose: true },
        ] {
            for packages in [false, true] {
                let result = run(
                    action,
                    Some("SYNTHETIC_UNAVAILABLE".into()),
                    false,
                    packages,
                    console,
                );
                assert_eq!(
                    result.unwrap_err(),
                    "Local baseline storage is available on macOS and Linux."
                );
            }
        }
    }
}
