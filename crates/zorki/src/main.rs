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
mod terminal;

use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use zorki_core::coverage::Coverage;
use zorki_core::mcp::{AnalysisError, ErrorKind, Format, Report, SourceRole, diff, scan};

use args::{Args, Command, DemoScenario};
use discovery::project::ProjectResult;
use discovery::{DiscoveryPlan, RequestedEvidence};
use output::plain;
use terminal::{Console, Phase};

fn main() -> ExitCode {
    let args = match args::parse() {
        Ok(args) => args,
        Err(status) => return status,
    };
    if let Some(Command::Check {
        directory,
        ci: true,
        ..
    }) = &args.command
    {
        return check_project_ci(directory);
    }
    let console = Console::detect(&args);
    if let Err(status) = check_output_consent(&args, console) {
        return status;
    }
    execute(args.command, console)
}

/// Refuse redirected or CI output that could carry local identifiers.
fn check_output_consent(args: &Args, console: Console) -> Result<(), ExitCode> {
    let needs_consent = args
        .command
        .as_ref()
        .is_none_or(Command::requires_output_consent);
    if !needs_consent || args.allow_redirected_output {
        return Ok(());
    }
    if console.stdout_terminal && !console.ci {
        return Ok(());
    }
    console.error("local identifiers could appear in logs. Use --allow-redirected-output to allow redirected output or CI for this run.");
    Err(ExitCode::FAILURE)
}

fn execute(command: Option<Command>, console: Console) -> ExitCode {
    match command {
        None => inventory(console, None),
        Some(Command::List { scope, detail }) => {
            inventory(console, Some((scope, detail.verbose > 0)))
        }
        Some(Command::Review {
            scope,
            detail,
            packages,
        }) => {
            let ((inventory, report), elapsed) = console.measure(Phase::Instructions, |activity| {
                let plan = discovery::ReviewPlan::for_cli(scope.project, scope.user_only, packages);
                let result = discovery::review(&plan, |reviewed| {
                    activity.advance(Phase::Scripts, Some(reviewed));
                });
                let count = if packages {
                    result
                        .1
                        .packages()
                        .map(|packages| packages.summary().inspected)
                } else {
                    Some(result.1.bodies_reviewed())
                };
                (result, count)
            });
            print_text(console, ExitCode::SUCCESS, Some(elapsed), |out| {
                plain::render_review(out, &inventory, &report, detail.verbose > 0)
            })
        }
        Some(Command::Check {
            directory, detail, ..
        }) => check_project(console, &directory, detail.verbose > 0),
        Some(Command::Inspect {
            directory,
            detail,
            json,
        }) => inspect_package(console, &directory, detail.verbose > 0, json),
        Some(Command::Explain { id }) => plain::explain::run(id.as_deref(), console),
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
            snapshot::run(action, scope.project, scope.user_only, packages, console)
        }
        Some(Command::Changes {
            scope,
            detail,
            packages,
        }) => snapshot::run(
            snapshot::Action::Changes {
                verbose: detail.verbose > 0,
            },
            scope.project,
            scope.user_only,
            packages,
            console,
        ),
        Some(Command::Demo { scenario: None }) => {
            let inspection = demo::skill_report();
            print_text(console, ExitCode::SUCCESS, None, |out| {
                plain::render_skill_demo(out, &inspection)
            })
        }
        Some(Command::Demo {
            scenario: Some(DemoScenario::Mcp),
        }) => render_selected(console, demo::mcp_report(), true, None),
        Some(Command::Scan { file, format }) => {
            scan_configuration(console, || scan_file(&file, format))
        }
        Some(Command::Diff {
            before,
            after,
            format,
        }) => scan_configuration(console, || diff_files(&before, &after, format)),
    }
}

fn inventory(console: Console, list: Option<(args::Scope, bool)>) -> ExitCode {
    let (project, user_only, verbose, list) = match list {
        Some((scope, verbose)) => (scope.project, scope.user_only, verbose, true),
        None => (None, false, false, false),
    };
    let (inventory, elapsed) = console.measure(Phase::Discover, |_| {
        let plan = DiscoveryPlan::for_cli(project, user_only, RequestedEvidence::Inventory);
        let inventory = discovery::collect(&plan);
        let count = inventory.skill_count();
        (inventory, Some(count))
    });
    print_text(console, ExitCode::SUCCESS, Some(elapsed), |out| {
        if list {
            plain::render_inventory(out, &inventory, verbose)
        } else {
            plain::render_summary(out, &inventory)
        }
    })
}

fn scan_configuration(console: Console, run: impl FnOnce() -> Result<Report, String>) -> ExitCode {
    let (result, elapsed) = console.measure(Phase::ReadConfiguration, |_| {
        let result = run();
        let count = result
            .as_ref()
            .ok()
            .map(|report| report.after().servers.len());
        (result, count)
    });
    render_selected(console, result, false, Some(elapsed))
}

fn scan_file(path: &Path, format: Option<Format>) -> Result<Report, String> {
    let config = input::read(path, SourceRole::Current, format)?;
    scan(config.source()).map_err(analysis_error)
}

fn diff_files(before: &Path, after: &Path, format: Option<Format>) -> Result<Report, String> {
    let before = input::read(before, SourceRole::Before, format)?;
    let after = input::read(after, SourceRole::After, format)?;
    diff(before.source(), after.source()).map_err(analysis_error)
}

fn analysis_error(error: AnalysisError) -> String {
    let mut kind = error.kind;
    if let ErrorKind::InvalidSetting { server, .. } = &mut kind {
        *server = None;
    }
    format!("{} source: {kind}", input::source_role(error.role))
}

fn render_selected(
    console: Console,
    result: Result<Report, String>,
    demo: bool,
    elapsed: Option<Duration>,
) -> ExitCode {
    match result {
        Ok(report) => print_text(console, ExitCode::SUCCESS, elapsed, |out| {
            plain::render(out, &report, demo)
        }),
        Err(message) => {
            console.error(message);
            ExitCode::FAILURE
        }
    }
}

fn check_project(console: Console, directory: &Path, verbose: bool) -> ExitCode {
    let (result, elapsed) = console.measure(Phase::ProjectSources, |activity| {
        let result = discovery::project::check(directory, || {
            activity.advance(Phase::ProjectSkills, None);
        });
        let inspected = result
            .as_ref()
            .ok()
            .map(|report| report.summary.scripts_inspected);
        (result, inspected)
    });
    let report = match result {
        Ok(report) => report,
        Err(issue) => {
            console.error(format_args!("Selected project directory · {issue}."));
            return ExitCode::FAILURE;
        }
    };
    let status = match report.summary.result() {
        ProjectResult::Empty | ProjectResult::Complete | ProjectResult::Limited => {
            ExitCode::SUCCESS
        }
        ProjectResult::Partial => ExitCode::FAILURE,
    };
    print_text(console, status, Some(elapsed), |out| {
        plain::render_project(out, &report, verbose)
    })
}

fn check_project_ci(directory: &Path) -> ExitCode {
    let result = discovery::project::check(directory, || {}).map(|report| report.summary);
    let mut out = BufWriter::new(io::stdout().lock());
    let written = match result {
        Ok(summary) => output::project_ci::render(&mut out, &summary),
        Err(_) => {
            let _ = writeln!(
                io::stderr().lock(),
                "zorki: selected project directory unavailable."
            );
            output::project_ci::render_failed(&mut out)
        }
    };
    match written.and_then(|status| out.flush().map(|()| status)) {
        Ok(status) => status,
        Err(_) => {
            let _ = writeln!(
                io::stderr().lock(),
                "zorki: could not write project check summary."
            );
            ExitCode::FAILURE
        }
    }
}

fn inspect_package(console: Console, directory: &Path, verbose: bool, json: bool) -> ExitCode {
    let (inspection, elapsed) = console.measure(Phase::Instructions, |activity| {
        let result = discovery::selected::inspect(directory, || {
            activity.advance(Phase::Scripts, Some(1));
        });
        let count = result
            .as_ref()
            .ok()
            .map(|inspection| inspection.summary().inspected);
        (result, count)
    });
    let inspection = match inspection {
        Ok(inspection) => inspection,
        Err(error) => {
            console.error(error);
            return ExitCode::FAILURE;
        }
    };
    let status = match inspection.review().coverage() {
        Coverage::Complete | Coverage::Limited => ExitCode::SUCCESS,
        Coverage::Partial => ExitCode::FAILURE,
    };
    if json {
        print_report(status, |out| {
            if console.ci {
                output::json::v1::render_inspect_ci(out, &inspection)
            } else {
                output::json::v1::render_inspect(out, &inspection)
            }
        })
    } else {
        print_text(console, status, Some(elapsed), |out| {
            plain::render_inspect(out, &inspection, verbose)
        })
    }
}

#[cfg(test)]
fn text(out: &mut dyn Write) -> plain::Text<'_> {
    plain::Text::new(out, plain::Layout::PLAIN)
}

fn print_text(
    console: Console,
    status: ExitCode,
    elapsed: Option<Duration>,
    render: impl FnOnce(&mut plain::Text<'_>) -> io::Result<()>,
) -> ExitCode {
    print_report(status, |out| {
        // A legacy GitHub command prefix is interpreted anywhere in a line.
        // Check the whole human report so the prefix cannot span write calls.
        if console.ci {
            let mut buffer = Vec::new();
            render(&mut plain::Text::new(&mut buffer, console.layout))?;
            return write_ci_text(out, &buffer);
        }
        let mut text = plain::Text::new(out, console.layout);
        render(&mut text)?;
        if let Some(elapsed) = elapsed.filter(|_| console.elapsed) {
            text.elapsed(elapsed)?;
        }
        Ok(())
    })
}

fn write_ci_text(out: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    let text = std::str::from_utf8(bytes).map_err(io::Error::other)?;
    let mut safe = std::borrow::Cow::Borrowed(text);
    for (marker, escaped) in [
        ("##[", r"##\u{5b}"),
        ("::", r":\u{3a}"),
        ("section_start:", r"section_start\u{3a}"),
        ("section_end:", r"section_end\u{3a}"),
    ] {
        if safe.contains(marker) {
            safe = std::borrow::Cow::Owned(safe.replace(marker, escaped));
        }
    }
    out.write_all(safe.as_bytes())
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
