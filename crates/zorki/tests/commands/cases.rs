use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use unicode_width::UnicodeWidthStr;
use zorki_core::evidence::Capability;
use zorki_core::rules::{RULE_COUNT, rule_catalog};

use super::support::{Environment, output_with_exec_retry};
use super::{failure, report};

const CONSENT: &str = "--allow-redirected-output";
const COMMANDS: &[&str] = &[
    "list", "review", "snapshot", "changes", "check", "inspect", "scan", "diff", "explain", "demo",
];
const MANIFEST: &[u8] = include_bytes!("../fixtures/packages/report-format.md");
const NETWORK: &[u8] = include_bytes!("../fixtures/packages/network.txt");

fn assert_width(text: &str) {
    for line in text.lines() {
        assert!(line.width() <= 80, "{line}");
    }
}

#[test]
fn help_groups_the_available_commands_and_works_in_ci() {
    let f = Environment::new("work");
    let help = report(f.run_ci(&["--help"]));
    assert_eq!(
        help,
        include_str!("../fixtures/commands/help.txt").replace("\r\n", "\n")
    );
    for command in COMMANDS {
        assert!(
            help.lines()
                .any(|line| line.starts_with(&format!("  {command} ")))
        );
        let flags = report(f.run_ci(&[command, "--help"]));
        assert!(flags.contains(&format!("Usage: zorki {command}")));
        assert!(flags.contains("Exit status"));
        if matches!(*command, "snapshot" | "changes") {
            assert!(flags.contains("State storage requires macOS or Linux."));
        }
        if *command == "changes" {
            assert!(flags.contains("Use 'zorki diff BEFORE AFTER'"));
        }
        if *command == "check" {
            assert!(flags.contains("42  Partial check with --ci"));
        }
        assert_width(&flags);
    }
    for unavailable in ["policy", "json", "sarif"] {
        assert_eq!(f.run_ci(&[unavailable]).status.code(), Some(2));
    }
    assert_eq!(report(f.run_ci(&["-h"])), help);
    let version = report(f.run_ci(&["-V"]));
    assert_eq!(version, report(f.run_ci(&["--version"])));
    assert_width(&help);
    assert!(!f.state.exists());
}

#[test]
fn demo_help_and_invalid_arguments_are_explicit() {
    let f = Environment::new("work");
    let help = report(f.run_ci(&["demo", "--help"]));
    assert_eq!(
        help,
        include_str!("../fixtures/commands/demo-help.txt").replace("\r\n", "\n")
    );
    let mcp_help = report(f.run_ci(&["demo", "mcp", "--help"]));
    assert!(mcp_help.contains("built-in synthetic MCP configurations"));
    assert!(mcp_help.contains("Exit status"));
    assert_width(&mcp_help);
    for args in [
        &["demo", "SYNTHETIC_UNKNOWN"][..],
        &["demo", "mcp", "SYNTHETIC_EXTRA"],
        &["demo", "--json"],
    ] {
        let output = f.run_ci(args);
        assert_eq!(output.status.code(), Some(2));
        assert!(!failure(output).contains("SYNTHETIC_"));
    }
}

#[test]
fn skill_demo_matches_the_selected_formatter_evidence() {
    let f = Environment::new("work");
    f.manifest("work/report-format", MANIFEST);
    f.script("work/report-format", "format.py", NETWORK);
    let demo = report(f.run_ci(&["demo"]));
    let inspect = report(f.run(&["inspect", "report-format"]));
    for evidence in [
        "report-format",
        "review[CAP-001] Network access",
        "Code          scripts/format.py:2",
        "Instructions  No matching direct instruction detected",
        "Coverage: Complete",
        "0 security findings",
    ] {
        assert!(inspect.contains(evidence), "{inspect}");
        assert!(demo.contains(evidence), "{demo}");
    }
    assert_width(&demo);
    assert!(demo.lines().count() <= 24, "{demo}");
}

#[test]
fn copied_binary_runs_both_demos_without_discovery_or_state_changes() {
    let f = Environment::new("outside project");
    let home = f.write(
        "home/.codex/config.toml",
        b"[mcp_servers.SYNTHETIC_HOME]\ncommand = 'marker'\n",
    );
    let project = f.manifest(
        "outside project/.agents/skills/synthetic-project-marker",
        b"---\nname: synthetic-project-marker\ndescription: Check a sample.\n---\nReview the synthetic example.\n",
    );
    let state = f.write("state/keep.json", b"synthetic state\n");
    let temporary = f.temp.0.join("tmp");
    fs::create_dir(&temporary).unwrap();
    let binary = f
        .project
        .join(format!("zorki{}", std::env::consts::EXE_SUFFIX));
    fs::copy(env!("CARGO_BIN_EXE_zorki"), &binary).unwrap();

    let run = |args: &[&str]| {
        let mut command = Command::new(&binary);
        command
            .current_dir(&f.project)
            .env("HOME", &f.home)
            .env("USERPROFILE", &f.home)
            .env_remove("CODEX_HOME")
            .env("ZORKI_STATE_DIR", &f.state)
            .env("TMPDIR", &temporary)
            .env("TEMP", &temporary)
            .env("TMP", &temporary)
            .env("PATH", "")
            .env("CI", "true")
            .args(args);
        output_with_exec_retry(&mut command).unwrap()
    };

    let inventory = report(run(&["list", CONSENT]));
    assert!(inventory.contains("SYNTHETIC_HOME"), "{inventory}");
    assert!(
        inventory.contains("synthetic-project-marker"),
        "{inventory}"
    );

    let before = tree_stamp(&f.temp.0);
    let markers = [&home, &project, &state];
    let contents = markers.map(|path| fs::read(path).unwrap());
    for (args, evidence) in [
        (&["demo"][..], "review[CAP-001] Network access"),
        (&["demo", "mcp"], "Changes (1)"),
    ] {
        let output = report(run(args));
        assert!(output.contains(evidence), "{output}");
        assert!(!output.contains("SYNTHETIC_"));
        assert!(!output.contains("synthetic-project-marker"));
        assert!(!output.contains(f.temp.0.to_str().unwrap()));
        assert_eq!(output, report(run(args)));
    }
    for args in [&[][..], &["inspect", "missing"]] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(1));
        assert!(failure(output).contains(CONSENT));
    }
    assert_eq!(tree_stamp(&f.temp.0), before);
    assert_eq!(markers.map(|path| fs::read(path).unwrap()), contents);
}

fn tree_stamp(directory: &Path) -> Vec<(PathBuf, u64, Option<SystemTime>)> {
    let mut stamp = Vec::new();
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        let metadata = fs::symlink_metadata(&path).unwrap();
        if metadata.is_dir() {
            stamp.extend(tree_stamp(&path));
        }
        // On Windows, compare directory entries without their write times.
        // The copied binary's parent can report a different time on the next scan.
        let modified = if cfg!(windows) && metadata.is_dir() {
            None
        } else {
            Some(metadata.modified().unwrap())
        };
        stamp.push((path, metadata.len(), modified));
    }
    stamp.sort_unstable();
    stamp
}

#[cfg(target_os = "linux")]
#[test]
fn both_demos_report_an_output_failure() {
    for args in [&["demo"][..], &["demo", "mcp"]] {
        let stdout = std::process::Stdio::from(
            fs::OpenOptions::new()
                .write(true)
                .open("/dev/full")
                .unwrap(),
        );
        let output = super::zorki().args(args).stdout(stdout).output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(failure(output).contains("could not write report"));
    }
}

#[test]
fn explain_covers_the_core_catalog_and_never_echoes_bad_ids() {
    let f = Environment::new("work");
    let rules = rule_catalog();
    assert_eq!(rules.len(), RULE_COUNT);
    for rule in rules {
        let text = report(f.run_ci(&["explain", rule.id.as_str()]));
        assert!(text.starts_with(&format!("{} · {}", rule.id, rule.title)));
        for field in [
            "Priority",
            "Confidence",
            "Basis",
            "What to review",
            "Limits",
        ] {
            assert!(text.contains(field), "{}: {field}", rule.id);
        }
        assert_eq!(
            text,
            report(f.run_ci(&["explain", &rule.id.as_str().to_ascii_lowercase()]))
        );
        assert_width(&text);
    }
    for capability in Capability::ALL {
        let id = capability.id();
        let text = report(f.run_ci(&["explain", id]));
        assert!(text.starts_with(&format!("{id} · ")));
        assert!(text.contains("Type        Capability"));
        assert!(text.contains("Evidence"));
        assert!(text.contains(zorki_core::skill_package::ANALYZER));
        assert!(!text.contains("Priority"));
        assert_eq!(
            text,
            report(f.run_ci(&["explain", &id.to_ascii_lowercase()]))
        );
        assert_width(&text);
    }
    for (id, golden) in [
        (
            "SKL-001",
            include_str!("../fixtures/commands/explain-skl.txt"),
        ),
        (
            "CAP-001",
            include_str!("../fixtures/commands/explain-cap.txt"),
        ),
    ] {
        assert_eq!(
            report(f.run_ci(&["explain", id])),
            golden.replace("\r\n", "\n")
        );
    }
    for args in [
        &["explain"][..],
        &["explain", "SYNTHETIC_\u{1b}[31m\nSECRET"],
    ] {
        let result = f.run_ci(args);
        assert_eq!(result.status.code(), Some(2));
        let error = failure(result);
        assert!(!error.contains("SYNTHETIC_"));
        assert!(!error.contains('\u{1b}'));
        assert!(error.contains("zorki explain CAP-001"));
        for id in rule_catalog()
            .map(|rule| rule.id.as_str())
            .chain(Capability::ALL.map(Capability::id))
        {
            assert!(error.contains(id));
        }
    }
    assert!(!f.state.exists());
}

#[test]
fn retired_and_malformed_invocations_fail_before_consent_and_filesystem_access() {
    let f = Environment::new("work");
    for args in [
        &["--review"][..],
        &["--review", "--packages", "--verbose"],
        &["--user-only"],
        &["--project", "./project", "--verbose"],
        &["--verbose", "inspect", "./skill"],
        &["--allow-redirected-discovery"],
        &["list", "--project", "SYNTHETIC_\u{1b}", "--user-only"],
        &["review", "--packages", "--packages"],
        &["inspect", "SYNTHETIC_missing", "--packages"],
        &["snapshot", "--replace", "--delete"],
        &["snapshot", "--packages", "--replace", "--delete"],
        &["snapshot", "-v"],
        &[
            "changes",
            "--packages",
            "--project",
            "SYNTHETIC_path",
            "--user-only",
        ],
        &["changes", "--unknown=SYNTHETIC_\u{1b}"],
        &["scan"],
        &["diff", "SYNTHETIC_path"],
        &[CONSENT, "review", CONSENT],
    ] {
        let result = f.run_ci(args);
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        let error = failure(result);
        assert!(error.contains("zorki --help"));
        assert!(!error.contains("SYNTHETIC_"));
        assert!(!error.contains(CONSENT));
        assert!(!f.state.exists());
    }
}

#[test]
fn private_commands_gate_in_ci_and_when_redirected() {
    let f = Environment::new("work");
    f.temp
        .write("home/.agents/skills/report-format/SKILL.md", MANIFEST);
    for ci in ["", "true"] {
        for args in [
            &[][..],
            &["list"],
            &["review"],
            &["review", "--packages"],
            &["inspect", "SYNTHETIC_missing"],
            &["snapshot"],
            &["snapshot", "--replace"],
            &["snapshot", "--delete"],
            &["changes", "-v"],
        ] {
            let result = f.command().env("CI", ci).args(args).output().unwrap();
            assert_eq!(result.status.code(), Some(1), "{args:?}");
            let error = failure(result);
            assert!(error.contains(CONSENT));
            assert!(!error.contains("SYNTHETIC_"));
            assert!(!error.contains("report-format"));
            assert!(!error.contains("Not found"));
            assert!(!f.state.exists());
        }
    }
    let missing = f.run_ci(&[CONSENT, "inspect", "SYNTHETIC_missing"]);
    assert_eq!(missing.status.code(), Some(1));
    let error = failure(missing);
    assert!(error.contains("Selected package directory"));
    assert!(!error.contains("SYNTHETIC_"));
    assert!(!f.state.exists());
}

#[test]
fn summary_counts_empty_and_thirteen_skill_environments_without_reviewing_scripts() {
    let f = Environment::new("work");
    let empty = report(f.run_ci(&[CONSENT]));
    assert!(empty.contains("0 assistant configuration files · 0 skills · 0 MCP servers"));
    assert!(!empty.contains("Coverage: Partial"));
    for i in 0..13 {
        let name = format!("sample-{i:02}");
        f.temp.write(
            &format!("home/.agents/skills/{name}/SKILL.md"),
            format!("---\nname: {name}\ndescription: Check a report.\n---\nRun the script.\n")
                .as_bytes(),
        );
    }
    let script = f
        .temp
        .write("home/.agents/skills/sample-00/scripts/oversize.py", b"");
    fs::File::options()
        .write(true)
        .open(script)
        .unwrap()
        .set_len(zorki_core::MAX_INPUT_BYTES as u64 + 1)
        .unwrap();

    let summary = report(f.run_ci(&[CONSENT]));
    assert_eq!(
        summary,
        include_str!("../fixtures/commands/summary.txt").replace("\r\n", "\n")
    );
    assert_width(&summary);
    let review = report(f.run_ci(&["review", "--packages", CONSENT]));
    assert!(review.contains("File exceeds the 1 MiB limit"));
    assert!(review.contains("SKL-004"));
    assert!(review.contains("Coverage: Partial"));
    assert!(!f.state.exists());

    f.temp.write("codex/config.toml", b"[SYNTHETIC_BAD_TOML");
    let partial = report(f.run_ci(&[CONSENT]));
    assert!(partial.contains("1 assistant configuration file"));
    assert!(partial.contains("Coverage: Partial · 1 assistant source unavailable or invalid"));
    assert!(partial.contains("Run 'zorki list'"));
    assert!(!partial.contains("SYNTHETIC_BAD_TOML"));
    assert_width(&partial);
}

#[test]
fn scoped_commands_keep_global_flags_independent_of_scope() {
    let f = Environment::new("work");
    for (root, name) in [
        ("home", "user-skill"),
        ("work", "current-skill"),
        ("alternate", "selected-skill"),
    ] {
        f.temp.write(
            &format!("{root}/.agents/skills/{name}/SKILL.md"),
            format!(
                "---\nname: {name}\ndescription: Check a report.\n---\nRun the local script.\n"
            )
            .as_bytes(),
        );
    }
    for command in ["list", "review"] {
        let selected = report(f.run_ci(&[CONSENT, command, "--project", "../alternate", "-v"]));
        assert_eq!(
            selected,
            report(f.run_ci(&[command, "--project", "../alternate", "--verbose", CONSENT]))
        );
        assert!(selected.contains("user-skill"));
        assert!(selected.contains("selected-skill"));
        assert!(!selected.contains("current-skill"));
        let user = report(f.run_ci(&[command, "--user-only", "-v", CONSENT]));
        assert!(user.contains("user-skill"));
        assert!(!user.contains("selected-skill"));
        assert!(!user.contains("current-skill"));
    }
    assert!(!f.state.exists());
}

#[test]
fn selected_commands_accept_spaces_and_a_double_dash_in_ci() {
    let f = Environment::new("work");
    f.temp.write(
        "codex/config.toml",
        b"[mcp_servers.SYNTHETIC_DISCOVERY]\ncommand = 'hidden'\n",
    );
    f.temp.write("work/Space package/SKILL.md", MANIFEST);
    f.temp
        .write("work/Space package/scripts/format.py", NETWORK);
    f.temp.write(
        "work/-config with spaces.toml",
        b"[mcp_servers.selected]\ncommand = 'SECRET_command'\n",
    );
    f.temp.write(
        "work/before with spaces.toml",
        b"[mcp_servers.selected]\nenabled = false\ncommand = 'secret'\n",
    );
    for (args, marker) in [
        (
            &["inspect", "Space package", CONSENT][..],
            "scripts/format.py:2",
        ),
        (
            &["scan", "--", "-config with spaces.toml"],
            "mcp_servers.selected",
        ),
        (
            &[
                "diff",
                "--",
                "before with spaces.toml",
                "-config with spaces.toml",
            ],
            "server enabled",
        ),
        (&["demo"], "Built-in Skill demo"),
        (&["demo", "mcp"], "Built-in MCP demo"),
    ] {
        let output = report(f.run_ci(args));
        assert!(output.contains(marker), "{output}");
        assert!(!output.contains("SYNTHETIC_DISCOVERY"));
        assert!(!output.contains("SECRET_command"));
        assert!(!output.contains(f.temp.0.to_str().unwrap()));
    }
    assert!(!f.state.exists());
}

#[test]
fn quiet_inventory_keeps_configuration_warnings() {
    let f = Environment::new("work");
    f.write("codex/config.toml", b"[mcp_servers.synthetic]\n");
    let output = report(f.run_ci(&["list", "--quiet", CONSENT]));
    assert!(output.contains("1 configuration warning"), "{output}");
    assert!(!output.contains("synthetic"), "{output}");
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn quiet_package_changes_counts_an_mcp_only_edit() {
    let f = Environment::new("work");
    f.write(
        "codex/config.toml",
        b"[mcp_servers.synthetic]\ncommand = 'tool'\n",
    );
    report(f.run_ci(&["snapshot", "--packages", CONSENT]));
    f.write(
        "codex/config.toml",
        b"[mcp_servers.synthetic]\ncommand = 'tool'\nenabled = false\n",
    );
    let output = report(f.run_ci(&["changes", "--packages", "--quiet", CONSENT]));
    assert!(
        output.contains("MCP · 0 added · 1 modified · 0 removed · 0 unknown"),
        "{output}"
    );
    assert!(!output.contains("synthetic"), "{output}");
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn scoped_snapshot_writes_state_and_changes_remains_read_only_in_ci() {
    let f = Environment::new("work");
    f.temp
        .write("alternate/.agents/skills/report-format/SKILL.md", MANIFEST);
    let missing = f.run_ci(&["changes", "--project", "../alternate", CONSENT]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(failure(missing).contains("No baseline"));
    assert!(!f.state.exists());

    report(f.run_ci(&[CONSENT, "snapshot", "--project", "../alternate"]));
    let entries = || {
        fs::read_dir(&f.state)
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                (path.clone(), fs::read(path).unwrap())
            })
            .collect::<Vec<_>>()
    };
    let saved = entries();
    assert_eq!(saved.len(), 1);
    let details = report(f.run_ci(&["changes", "--project", "../alternate", "-v", CONSENT]));
    assert_eq!(
        details,
        report(f.run_ci(&[CONSENT, "changes", "--project", "../alternate", "--verbose"]))
    );
    assert_eq!(entries(), saved);
    report(f.run_ci(&["snapshot", "--project", "../alternate", "--delete", CONSENT]));
    assert!(entries().is_empty());
}

#[test]
fn large_comparison_preserves_all_sixteen_change_positions() {
    let f = Environment::new("work");
    f.temp.write(
        "work/before.toml",
        include_bytes!("../fixtures/comparison/before.toml"),
    );
    f.temp.write(
        "work/after.toml",
        include_bytes!("../fixtures/comparison/after.toml"),
    );
    let output = report(f.run_ci(&["diff", "before.toml", "after.toml"]));
    let (_, changes) = output.split_once("\nChanges (16)\n").unwrap();
    let signals = changes
        .lines()
        .filter_map(|line| {
            let line = line.strip_prefix("    ")?;
            matches!(line.as_bytes().first(), Some(b'+' | b'-' | b'~'))
                .then(|| line.split(" | ").next().unwrap())
        })
        .collect::<Vec<_>>();
    assert_eq!(
        signals,
        [
            "~ server disabled",
            "+ server added",
            "- \"knowledge_base.articles.translations.publication_status.read\"",
            "+ \"knowledge_base.articles.translations.publication_status.update\"",
            "~ server enabled",
            "- server removed",
            "+ \"messages.send\"",
            "~ transport category changed",
            "+ \"pull_requests.create\"",
            "- \"pull_requests.merge\"",
            "- explicit allow list removed; available tools remain unknown",
            "~ \"files.write\"",
            "+ \"issues.archive\"",
            "- \"issues.assign\"",
            "+ \"issues.update\"",
            "+ \"exports.create\"",
        ]
    );
}
