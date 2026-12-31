use std::fs;

use unicode_width::UnicodeWidthStr;
use zorki_core::evidence::Capability;
use zorki_core::rules::{RULE_COUNT, rule_catalog};

use super::support::Environment;
use super::{failure, report};

const CONSENT: &str = "--allow-redirected-output";
const COMMANDS: &[&str] = &[
    "list", "review", "snapshot", "changes", "inspect", "scan", "diff", "explain", "demo",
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
        assert_width(&flags);
    }
    for unavailable in ["check", "policy", "json", "sarif"] {
        assert_eq!(f.run_ci(&[unavailable]).status.code(), Some(2));
    }
    assert_eq!(report(f.run_ci(&["-h"])), help);
    let version = report(f.run_ci(&["-V"]));
    assert_eq!(version, report(f.run_ci(&["--version"])));
    assert_width(&help);
    assert!(!f.state.exists());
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
        &["--cli", "list", "--cli"],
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
            &["--cli"],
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

    let summary = report(f.run_ci(&["--cli", CONSENT]));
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
    assert!(partial.contains("Coverage: Partial. 1 assistant source unavailable or invalid."));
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
        let selected =
            report(f.run_ci(&["--cli", CONSENT, command, "--project", "../alternate", "-v"]));
        assert_eq!(
            selected,
            report(f.run_ci(&[
                command,
                "--project",
                "../alternate",
                "--verbose",
                "--cli",
                CONSENT
            ]))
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
        (&["demo"], "built-in demo"),
    ] {
        let output = report(f.run_ci(args));
        assert!(output.contains(marker), "{output}");
        assert!(!output.contains("SYNTHETIC_DISCOVERY"));
        assert!(!output.contains("SECRET_command"));
        assert!(!output.contains(f.temp.0.to_str().unwrap()));
    }
    assert!(!f.state.exists());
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
        include_bytes!("../fixtures/browser/before.toml"),
    );
    f.temp.write(
        "work/after.toml",
        include_bytes!("../fixtures/browser/after.toml"),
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
