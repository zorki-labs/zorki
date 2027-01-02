use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::error::ErrorKind;
use clap::{ArgAction, Parser, Subcommand, ValueEnum};
use zorki_core::mcp::Format;

use crate::discovery::parse_format;

const ROOT_HELP: &str = "\
See what your AI agents can access.

Usage: zorki [OPTIONS] [COMMAND]

Without a command, show a local environment summary.

Local environment
  list       Show assistant configurations, Skills and MCP declarations
  review     Review discovered Skill instructions and optional scripts
  snapshot   Save, replace or delete a local environment baseline
  changes    Compare the current environment with its saved baseline

Selected inputs
  check      Check a directory for project Skills and MCP declarations
  inspect    Review one downloaded Skill and its supported scripts
  scan       Analyze a selected assistant configuration
  diff       Compare two selected assistant configurations

Reference and demo
  explain    Explain a security rule or capability
  demo       Try the built-in Skill or MCP demo

Options
  --allow-redirected-output   Allow local identifiers in redirected output or CI
  --quiet                     Show counts and coverage for human reports
  --color <WHEN>              Set color to auto, always or never [default: auto]
  --no-progress               Disable live updates on stderr
  -h, --help                  Print help
  -V, --version               Print version

Examples
  zorki check .
  zorki check . --ci
  zorki demo
  zorki demo mcp
  zorki review --packages -v
  zorki inspect ./report-format
  zorki explain CAP-001

Run 'zorki COMMAND --help' for command options and exit statuses.
";

const DEMO_EXIT_STATUS: &str =
    "Exit status\n  0  Demo produced\n  1  Output unavailable\n  2  Invalid arguments";

#[derive(Parser)]
#[command(
    bin_name = "zorki",
    version,
    about = "See what your AI agents can access.",
    override_help = ROOT_HELP,
    disable_help_subcommand = true
)]
pub(crate) struct Args {
    /// Allow local identifiers in redirected output or CI.
    #[arg(long, global = true)]
    pub(crate) allow_redirected_output: bool,
    /// Summarize reports. Excludes snapshot, explain, JSON and -v.
    #[arg(long, global = true)]
    pub(crate) quiet: bool,
    /// Set color for human output outside CI.
    #[arg(long, global = true, value_enum, default_value_t = Color::Auto)]
    pub(crate) color: Color,
    /// Disable live updates on stderr.
    #[arg(long, global = true)]
    pub(crate) no_progress: bool,
    #[command(subcommand)]
    pub(crate) command: Option<Command>,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum Color {
    Auto,
    Always,
    Never,
}

impl Args {
    pub(crate) fn machine_output(&self) -> bool {
        matches!(self.command, Some(Command::Inspect { json: true, .. }))
    }

    pub(crate) fn verbosity(&self) -> u8 {
        match &self.command {
            Some(
                Command::List { detail, .. }
                | Command::Review { detail, .. }
                | Command::Inspect { detail, .. }
                | Command::Check { detail, .. }
                | Command::Changes { detail, .. },
            ) => detail.verbose,
            _ => 0,
        }
    }
}

#[derive(clap::Args)]
pub(crate) struct Scope {
    /// Use this directory as the project root.
    #[arg(long, value_name = "DIR", conflicts_with = "user_only")]
    pub(crate) project: Option<PathBuf>,
    /// Inspect user locations only.
    #[arg(long)]
    pub(crate) user_only: bool,
}

#[derive(clap::Args)]
pub(crate) struct Detail {
    /// Show evidence and coverage details. Repeat for phases on stderr.
    #[arg(short, long, action = ArgAction::Count)]
    pub(crate) verbose: u8,
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Show assistant configurations, Skills and MCP declarations.
    #[command(
        long_about = "List declarations from user locations and the current project.\nUse --project to replace the project root or --user-only to omit it.\nLists source coverage, Skill locations and MCP declarations. -v adds details.\nThis command reads local metadata without inspecting instructions or scripts.",
        after_help = "Redirected output and CI require --allow-redirected-output before reading.\n\nExit status\n  0  Report produced, including partial coverage\n  1  Output unavailable or consent required\n  2  Invalid arguments"
    )]
    List {
        #[command(flatten)]
        scope: Scope,
        #[command(flatten)]
        detail: Detail,
    },
    /// Review discovered Skill instructions and optional scripts.
    #[command(
        long_about = "Review Skill instructions in user locations and the current project.\nUse --project to replace the project root or --user-only to omit it.\n--packages also reads supported Python and shell files under scripts/.\nUse 'zorki inspect DIR' to read one explicitly selected package.\n-v shows additional evidence, rule limitations and coverage. Read-only.",
        after_help = "Redirected output and CI require --allow-redirected-output before reading.\n\nExit status\n  0  Report produced, including findings or partial coverage\n  1  Output unavailable or consent required\n  2  Invalid arguments"
    )]
    Review {
        #[command(flatten)]
        scope: Scope,
        #[command(flatten)]
        detail: Detail,
        /// Inspect supported files directly under scripts/.
        #[arg(long)]
        packages: bool,
    },
    /// Check a directory for project Skills and MCP declarations.
    #[command(
        long_about = "Check an explicitly selected directory for Skills and MCP declarations.\nReads the root Skill, known project Skill locations, supported scripts and\nfixed project MCP files. Uses project sources only. -v adds coverage details.",
        after_help = "Examples\n  zorki check .\n  zorki check . --ci\n\nHuman reports require --allow-redirected-output in CI or when redirected.\n--ci allows the selected project read for counts-only output.\n\nExit status\n   0  Complete, limited or empty check, including findings\n   1  Unavailable root, output failure, consent required or partial human check\n   2  Invalid arguments\n  42  Partial check with --ci"
    )]
    Check {
        /// Directory to check.
        #[arg(value_name = "DIR")]
        directory: PathBuf,
        #[command(flatten)]
        detail: Detail,
        /// Write a counts-only summary for CI and redirected output.
        #[arg(long, conflicts_with = "verbose")]
        ci: bool,
    },
    /// Review one downloaded Skill and its supported scripts.
    #[command(
        long_about = "Review one local Skill before installation. Reads SKILL.md and supported\nPython and shell files directly under scripts/ in DIR. Lists other possible\ncode by name without opening it. Use --json for a versioned report, or -v\nfor detailed text. Read-only.",
        after_help = "Redirected output and CI require --allow-redirected-output before reading,\nincluding with --json. A partial inspection can produce a JSON document.\n\nExit status\n  0  Complete or limited inspection (including findings)\n  1  Unavailable or partial inspection, output failure, or consent required\n  2  Invalid arguments"
    )]
    Inspect {
        /// Directory containing SKILL.md.
        #[arg(value_name = "DIR")]
        directory: PathBuf,
        #[command(flatten)]
        detail: Detail,
        /// Write one JSON v1 report to stdout.
        #[arg(long, conflicts_with = "verbose")]
        json: bool,
    },
    /// Explain a security rule or capability.
    #[command(
        long_about = "Explain a built-in SKL rule or CAP category using a case-insensitive ID.\nReads no local configuration and works in CI and with redirected output.",
        override_usage = "zorki explain [OPTIONS] <ID>",
        after_help = "Example\n  zorki explain CAP-001\n\nExit status\n  0  Explanation produced\n  1  Output unavailable\n  2  Missing or unknown ID, or invalid arguments"
    )]
    Explain {
        // Validate alongside unknown IDs to show the same catalog for both errors.
        #[arg(value_name = "ID", hide = true)]
        id: Option<String>,
    },
    /// Analyze a selected assistant configuration.
    #[command(
        long_about = "Analyze a Codex, Cursor or Claude Code configuration. Known filenames\nand .toml select a format automatically. Use --format for other filenames.\nWorks in CI and with redirected output.",
        after_help = "Exit status\n  0  Report produced\n  1  Input or output unavailable, or invalid configuration\n  2  Invalid arguments"
    )]
    Scan {
        /// Assistant configuration file.
        #[arg(value_name = "FILE")]
        file: PathBuf,
        /// Configuration format [codex, cursor, claude-code].
        #[arg(long, value_name = "FORMAT", value_parser = parse_format)]
        format: Option<Format>,
    },
    /// Compare two selected assistant configurations.
    #[command(
        long_about = "Compare two configurations of the same format. Known filenames and .toml\nselect a format automatically. Use --format to select a format for both.\nUse 'zorki changes' to compare discovery with a saved local baseline.\nWorks in CI and with redirected output.",
        after_help = "Exit status\n  0  Report produced, including changes\n  1  Input or output unavailable, or invalid configuration\n  2  Invalid arguments"
    )]
    Diff {
        /// Earlier configuration file.
        #[arg(value_name = "BEFORE")]
        before: PathBuf,
        /// Later configuration file.
        #[arg(value_name = "AFTER")]
        after: PathBuf,
        /// Configuration format for both files [codex, cursor, claude-code].
        #[arg(long, value_name = "FORMAT", value_parser = parse_format)]
        format: Option<Format>,
    },
    /// Save, replace or delete a local environment baseline.
    #[command(
        long_about = "Save a private baseline for user locations and the current project.\nUse --project to replace the project root or --user-only to omit it.\n--packages selects a separate baseline with supported scripts and capabilities.\n--replace overwrites the selected baseline after a complete capture. --delete\nremoves it without scanning its sources. State storage requires macOS or Linux.",
        after_help = "Redirected output and CI require --allow-redirected-output before accessing\nsources or state.\n\nExit status\n  0  Operation completed\n  1  Incomplete capture, unavailable input or state, or consent required\n  2  Invalid arguments"
    )]
    Snapshot {
        #[command(flatten)]
        scope: Scope,
        /// Select the package baseline profile.
        #[arg(long)]
        packages: bool,
        /// Explicitly replace the existing baseline.
        #[arg(long, conflicts_with = "delete")]
        replace: bool,
        /// Delete the selected baseline without scanning.
        #[arg(long)]
        delete: bool,
    },
    /// Compare the current environment with its saved baseline.
    #[command(
        long_about = "Compare local discovery with an existing baseline. Use the same --project\nor --user-only selection and --packages profile as snapshot. -v shows before\nand after evidence and coverage. Read-only.\nState storage requires macOS or Linux.\nUse 'zorki diff BEFORE AFTER' to compare two configuration files.",
        after_help = "Redirected output and CI require --allow-redirected-output before accessing\nsources or state.\n\nExit status\n  0  Complete comparison, including changes\n  1  Incomplete comparison, unavailable input or state, or consent required\n  2  Invalid arguments"
    )]
    Changes {
        #[command(flatten)]
        scope: Scope,
        /// Compare the package baseline profile.
        #[arg(long)]
        packages: bool,
        #[command(flatten)]
        detail: Detail,
    },
    /// Try the built-in Skill or MCP demo.
    #[command(
        disable_help_subcommand = true,
        long_about = "Try a demo with built-in synthetic data.\nRun 'zorki demo' to inspect a local report formatter.\nRun 'zorki demo mcp' to compare two MCP configurations.\nBoth work offline, in CI and with redirected output.",
        after_help = DEMO_EXIT_STATUS
    )]
    Demo {
        #[command(subcommand)]
        scenario: Option<DemoScenario>,
    },
}

#[derive(Subcommand)]
pub(crate) enum DemoScenario {
    /// Compare two built-in synthetic MCP configurations.
    #[command(
        long_about = "Compare two built-in synthetic MCP configurations.\nWorks offline, in CI and with redirected output.",
        after_help = DEMO_EXIT_STATUS
    )]
    Mcp,
}

impl Command {
    pub(crate) fn requires_output_consent(&self) -> bool {
        match self {
            Self::List { .. }
            | Self::Review { .. }
            | Self::Inspect { .. }
            | Self::Check { .. }
            | Self::Snapshot { .. }
            | Self::Changes { .. } => true,
            Self::Explain { .. } | Self::Scan { .. } | Self::Diff { .. } | Self::Demo { .. } => {
                false
            }
        }
    }
}

pub(crate) fn parse() -> Result<Args, ExitCode> {
    let args = Args::try_parse().map_err(render_argument_error)?;
    validate_global_options()?;
    if matches!(args.command, Some(Command::Check { ci: true, .. }))
        && (args.quiet || matches!(args.color, Color::Always))
    {
        return Err(argument_error(
            "check --ci excludes --quiet and --color always",
        ));
    }
    if args.verbosity() > 2 {
        return Err(argument_error("use -v or -vv"));
    }
    if args.quiet
        && (args.verbosity() > 0
            || args.machine_output()
            || matches!(
                args.command,
                Some(Command::Snapshot { .. } | Command::Explain { .. })
            ))
    {
        return Err(argument_error(
            "quiet is available only on human reports without verbosity",
        ));
    }
    Ok(args)
}

fn validate_global_options() -> Result<(), ExitCode> {
    // Clap propagates a global after parsing each command, so duplicates on
    // opposite sides of a subcommand can survive its per-command checks.
    let mut seen = [false; 4];
    for arg in std::env::args_os().skip(1).take_while(|arg| arg != "--") {
        let value = arg.to_str().unwrap_or_default();
        let option = value.split_once('=').map_or(value, |(key, _)| key);
        let globals = [
            "--allow-redirected-output",
            "--quiet",
            "--color",
            "--no-progress",
        ];
        if let Some(index) = globals.iter().position(|key| *key == option)
            && std::mem::replace(&mut seen[index], true)
        {
            return Err(argument_error("repeated global option"));
        }
    }
    Ok(())
}

fn render_argument_error(error: clap::Error) -> ExitCode {
    let reason = match error.kind() {
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
            return match error.print() {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
                Err(_) => ExitCode::FAILURE,
            };
        }
        ErrorKind::UnknownArgument | ErrorKind::TooManyValues => "unexpected argument",
        ErrorKind::InvalidSubcommand => "unknown subcommand",
        ErrorKind::ArgumentConflict => "conflicting or repeated arguments",
        ErrorKind::MissingRequiredArgument | ErrorKind::TooFewValues => "missing required argument",
        _ => "invalid arguments",
    };
    // Clap may include raw argument values in its error text.
    argument_error(reason)
}

fn argument_error(reason: &str) -> ExitCode {
    eprintln!("zorki: {reason}. Run 'zorki --help' for usage.");
    ExitCode::from(2)
}
