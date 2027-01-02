mod args;
mod demo;
mod discovery;
mod evidence;
mod input;
mod local_fs;
mod output;
mod snapshot;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod state;

use std::io::{self, BufWriter, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

use zorki_core::coverage::Coverage;
use zorki_core::mcp::{Format, Report, SourceRole, diff, scan};

use args::{Args, Command, DemoScenario};
use discovery::{DiscoveryPlan, RequestedEvidence};
use output::plain;

fn main() -> ExitCode {
    let args = match args::parse() {
        Ok(args) => args,
        Err(status) => return status,
    };
    if let Err(status) = check_output_consent(&args) {
        return status;
    }
    execute(args.command)
}

/// Refuse redirected or CI output that could carry local identifiers.
fn check_output_consent(args: &Args) -> Result<(), ExitCode> {
    let needs_consent = args
        .command
        .as_ref()
        .is_none_or(Command::requires_output_consent);
    if !needs_consent || args.allow_redirected_output {
        return Ok(());
    }
    let interactive =
        io::stdout().is_terminal() && std::env::var_os("CI").is_none_or(|value| value.is_empty());
    if interactive {
        return Ok(());
    }
    eprintln!(
        "zorki: local identifiers could appear in logs. Use --allow-redirected-output to allow redirected output or CI for this run."
    );
    Err(ExitCode::FAILURE)
}

fn execute(command: Option<Command>) -> ExitCode {
    match command {
        None => {
            let plan = DiscoveryPlan::for_cli(None, false, RequestedEvidence::Inventory);
            let inventory = discovery::collect(&plan);
            print_report(ExitCode::SUCCESS, |out| {
                plain::render_summary(&mut text(out), &inventory)
            })
        }
        Some(Command::List { scope, detail }) => {
            let plan = DiscoveryPlan::for_cli(
                scope.project,
                scope.user_only,
                RequestedEvidence::Inventory,
            );
            let inventory = discovery::collect(&plan);
            print_report(ExitCode::SUCCESS, |out| {
                plain::render_inventory(&mut text(out), &inventory, detail.verbose)
            })
        }
        Some(Command::Review {
            scope,
            detail,
            packages,
        }) => {
            let plan = discovery::ReviewPlan::for_cli(scope.project, scope.user_only, packages);
            let (inventory, report) = discovery::review(&plan);
            print_report(ExitCode::SUCCESS, |out| {
                plain::render_review(&mut text(out), &inventory, &report, detail.verbose)
            })
        }
        Some(Command::Inspect {
            directory,
            detail,
            json,
        }) => inspect_package(&directory, detail.verbose, json),
        Some(Command::Explain { id }) => plain::explain::run(id.as_deref()),
        Some(Command::Snapshot {
            scope,
            packages,
            replace,
            delete,
        }) => {
            let action = if delete {
                snapshot::Action::Delete
            } else {
                snapshot::Action::Save { replace }
            };
            snapshot::run(action, scope.project, scope.user_only, packages)
        }
        Some(Command::Changes {
            scope,
            detail,
            packages,
        }) => snapshot::run(
            snapshot::Action::Changes {
                verbose: detail.verbose,
            },
            scope.project,
            scope.user_only,
            packages,
        ),
        Some(Command::Demo { scenario: None }) => {
            let inspection = demo::skill_report();
            print_report(ExitCode::SUCCESS, |out| {
                plain::render_skill_demo(&mut text(out), &inspection)
            })
        }
        Some(Command::Demo {
            scenario: Some(DemoScenario::Mcp),
        }) => render_selected(demo::mcp_report(), true),
        Some(Command::Scan { file, format }) => render_selected(scan_file(&file, format), false),
        Some(Command::Diff {
            before,
            after,
            format,
        }) => render_selected(diff_files(&before, &after, format), false),
    }
}

fn scan_file(path: &Path, format: Option<Format>) -> Result<Report, String> {
    let config = input::read(path, SourceRole::Current, format)?;
    scan(config.source()).map_err(|error| error.to_string())
}

fn diff_files(before: &Path, after: &Path, format: Option<Format>) -> Result<Report, String> {
    let before = input::read(before, SourceRole::Before, format)?;
    let after = input::read(after, SourceRole::After, format)?;
    diff(before.source(), after.source()).map_err(|error| error.to_string())
}

fn render_selected(result: Result<Report, String>, demo: bool) -> ExitCode {
    match result {
        Ok(report) => print_report(ExitCode::SUCCESS, |out| {
            plain::render(&mut text(out), &report, demo)
        }),
        Err(message) => {
            eprintln!("zorki: {message}");
            ExitCode::FAILURE
        }
    }
}

fn inspect_package(directory: &Path, verbose: bool, json: bool) -> ExitCode {
    let inspection = match discovery::selected::inspect(directory) {
        Ok(inspection) => inspection,
        Err(error) => {
            eprintln!("zorki: {error}");
            return ExitCode::FAILURE;
        }
    };
    let status = match inspection.review().coverage() {
        // The requested checks finished. The report names the unread code.
        Coverage::Complete | Coverage::Limited => ExitCode::SUCCESS,
        Coverage::Partial => ExitCode::FAILURE,
    };
    print_report(status, |out| {
        if json {
            output::json::v1::render_inspect(out, &inspection)
        } else {
            plain::render_inspect(&mut text(out), &inspection, verbose)
        }
    })
}

fn text(out: &mut dyn Write) -> plain::Text<'_> {
    plain::Text::new(out, plain::Layout::PLAIN)
}

fn print_report(
    analysis_status: ExitCode,
    render: impl FnOnce(&mut BufWriter<io::StdoutLock<'_>>) -> io::Result<()>,
) -> ExitCode {
    let mut out = BufWriter::new(io::stdout().lock());
    report_exit(analysis_status, render(&mut out).and_then(|()| out.flush()))
}

fn report_exit(analysis_status: ExitCode, written: io::Result<()>) -> ExitCode {
    match written {
        Ok(()) => analysis_status,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => analysis_status,
        Err(error) => {
            eprintln!("zorki: could not write report ({})", error.kind());
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_write_status_preserves_coverage_on_broken_pipe() {
        for analysis_status in [ExitCode::SUCCESS, ExitCode::FAILURE] {
            assert_eq!(report_exit(analysis_status, Ok(())), analysis_status);
            assert_eq!(
                report_exit(analysis_status, Err(io::ErrorKind::BrokenPipe.into())),
                analysis_status
            );
            assert_eq!(
                report_exit(analysis_status, Err(io::ErrorKind::PermissionDenied.into())),
                ExitCode::FAILURE
            );
        }
    }
}
