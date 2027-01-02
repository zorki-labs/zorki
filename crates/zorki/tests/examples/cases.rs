use std::fs;
use std::io::Write;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::{EXPECTED, failure, report, support::Environment};

const TEST_BINARY: &str = "./tools/zorki local";
const OUTSIDE_MANIFEST: &[u8] = b"---\nname: outside-example\ndescription: Check a sample.\n---\nReview the synthetic example.\n";

struct Demo {
    outside: Environment,
    temporary: PathBuf,
}

impl Demo {
    fn new() -> Self {
        let outside = Environment::new("outside project");
        outside.manifest("home/.agents/skills/outside-example", OUTSIDE_MANIFEST);
        outside.manifest(
            "outside project/.agents/skills/outside-example",
            OUTSIDE_MANIFEST,
        );
        outside.write(
            "codex/config.toml",
            b"[mcp_servers.outside-server]\ncommand = \"synthetic\"\n",
        );
        outside.write("state/keep.json", b"private synthetic state");
        let temporary = outside.temp.0.join("temporary workspaces");
        fs::create_dir(&temporary).unwrap();
        let binary = outside.project.join(TEST_BINARY);
        fs::create_dir(binary.parent().unwrap()).unwrap();
        symlink(env!("CARGO_BIN_EXE_zorki"), binary).unwrap();
        Self { outside, temporary }
    }

    fn command(&self, script: &Path) -> Command {
        let mut command = Command::new("/bin/sh");
        command
            .arg(script)
            .current_dir(&self.outside.project)
            .env_clear()
            .env("HOME", &self.outside.home)
            .env("CODEX_HOME", &self.outside.codex)
            .env("ZORKI_STATE_DIR", &self.outside.state)
            .env("TMPDIR", &self.temporary)
            .env("PATH", "/usr/bin:/bin")
            .env("CI", "true");
        command
    }

    fn example(&self, name: &str) -> Command {
        let mut command = self.command(&example_path("demo.sh"));
        command.args([name, TEST_BINARY]);
        command
    }

    fn run(&self, name: &str) -> String {
        let output = report(self.example(name).output().unwrap());
        assert!(!output.contains("outside-example"), "{output}");
        assert!(!output.contains("outside-server"), "{output}");
        self.assert_isolated();
        output
    }

    fn stub(&self, body: &str) -> PathBuf {
        let path = self.outside.project.join("tools/example stub");
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        path
    }

    fn assert_isolated(&self) {
        assert_eq!(fs::read_dir(&self.temporary).unwrap().count(), 0);
        assert_eq!(fs::read_dir(&self.outside.state).unwrap().count(), 1);
        assert_eq!(
            fs::read(self.outside.state.join("keep.json")).unwrap(),
            b"private synthetic state",
        );
        for manifest in [
            self.outside
                .home
                .join(".agents/skills/outside-example/SKILL.md"),
            self.outside
                .project
                .join(".agents/skills/outside-example/SKILL.md"),
        ] {
            assert_eq!(fs::read(manifest).unwrap(), OUTSIDE_MANIFEST);
        }
    }
}

fn example_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
}

#[test]
fn changes_matches_the_user_guide_and_works_in_parallel() {
    let demo = Demo::new();
    let start = || {
        demo.example("changes")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let (first, second) = (start(), start());
    let first = report(first.wait_with_output().unwrap());
    let second = report(second.wait_with_output().unwrap());
    assert_eq!(first, second);
    assert!(first.contains("Skills · 0 added · 1 modified · 0 removed · 0 unknown"));
    assert!(first.contains("Coverage: Complete"));
    let (_, after_command) = include_str!("../../../../docs/usage.md")
        .split_once("zorki changes --packages\n```")
        .expect("user guide command");
    let (_, after_fence) = after_command
        .split_once("```text\n")
        .expect("user guide output fence");
    let (excerpt, _) = after_fence
        .split_once("\n```")
        .expect("user guide output excerpt");
    assert!(!excerpt.is_empty() && first.contains(excerpt), "{first}");
    demo.assert_isolated();
}

#[test]
fn readme_excerpt_matches_the_builtin_skill_demo() {
    let readme = include_str!("../../../../README.md");
    let (_, sections) = readme.split_once("\n## Install\n").unwrap();
    let (install, quick_start) = sections.split_once("\n## Quick start\n").unwrap();
    assert!(install.contains("```sh\ncargo install --locked --path crates/zorki\n```"));
    let (commands, block) = quick_start.split_once("```text\n").unwrap();
    assert!(commands.contains("```sh\nzorki demo\n```"));
    let (excerpt, _) = block.split_once("\n```").unwrap();
    assert!(excerpt.starts_with("Zorki · Built-in Skill demo\n"));
    let output = report(super::zorki().args(["demo"]).output().unwrap());
    assert!(output.starts_with(&format!("{excerpt}\n")), "{output}");
}

#[test]
fn inspect_and_network_show_script_evidence_without_a_finding() {
    let demo = Demo::new();
    assert_eq!(
        demo.run("inspect"),
        include_str!("../fixtures/inspect/formatter.txt")
    );
    let network = demo.run("network");
    let (manifest_only, with_scripts) = network.split_once("\nWith script analysis\n\n").unwrap();
    assert!(manifest_only.contains("companion scripts not analyzed"));
    assert!(!manifest_only.contains("CAP-001"));
    assert_eq!(
        with_scripts,
        include_str!("../fixtures/packages/network-report.txt")
    );
}

#[test]
fn project_demo_shows_code_evidence_and_project_mcp_separately() {
    let output = Demo::new().run("project");
    for expected in [
        "Scope: selected directory only",
        "Coverage: Complete",
        "0 security findings · 1 capability observation",
        "0 in SKILL.md · 1 in code",
        "review[CAP-001]",
        "scripts/format.py:2",
        "1 MCP declaration · 1 configuration file parsed",
        "sample-docs",
    ] {
        assert!(output.contains(expected), "{expected}: {output}");
    }
    assert!(!output.contains("example.invalid"), "{output}");
}

#[test]
fn copies_and_inventory_report_only_the_synthetic_sources() {
    let demo = Demo::new();
    assert_eq!(
        demo.run("copies"),
        include_str!("../fixtures/review/changed.txt")
    );
    let inventory = demo.run("inventory");
    let reference = include_str!("../fixtures/inventory/expected.txt");
    for line in [
        "  0 assistant configuration files · 3 skills · 0 MCP servers",
        "  skills-lock.json · 1 entry",
        "  Lock-file evidence does not establish integrity or authorship.",
    ] {
        assert!(reference.contains(line) && inventory.lines().any(|actual| actual == line));
    }
    assert!(inventory.contains("Path: .agents/skills/lint-basics/SKILL.md"));
    assert!(
        inventory.contains("Origin: example-org/skills @ 001122334455 (lock file, lint-basics)")
    );
}

#[test]
fn mcp_matches_the_file_diff_and_explain_uses_the_built_in_catalog() {
    let demo = Demo::new();
    let mcp = demo.run("mcp");
    let (comparison, _) = mcp.split_once("\nUse your own files\n").unwrap();
    assert_eq!(
        comparison
            .replacen("Built-in MCP demo", "Configuration diff", 1)
            .trim_end(),
        EXPECTED.trim_end()
    );
    let diff = report(
        super::zorki()
            .arg("diff")
            .arg(super::example("before.toml"))
            .arg(super::example("after.toml"))
            .output()
            .unwrap(),
    );
    assert_eq!(diff, EXPECTED);
    let scan = report(
        super::zorki()
            .arg("scan")
            .arg(super::example("before.toml"))
            .output()
            .unwrap(),
    );
    assert!(scan.contains("mcp_servers.docs [disabled"));
    assert!(scan.contains("\"issues.read\"") && !scan.contains("issues.update"));

    let explain = demo.run("explain");
    assert!(explain.contains("CAP-001 · Network access\n  Type        Capability"));
    assert!(explain.contains(
        "SKL-003 · Same name, different instruction bodies\n  Type        Security finding"
    ));
    assert_eq!(explain.matches("What to review").count(), 2);
}

#[test]
fn partial_checks_the_cli_status_and_link_reason() {
    let demo = Demo::new();
    let partial = demo.run("partial");
    for expected in [
        "Coverage: Partial",
        "scripts/format.py · Skipped a link",
        "scripts/format.py · Unknown",
        "? CAP-001 Network access · Code",
        "Zorki exit status: 1 (expected partial coverage)",
    ] {
        assert!(partial.contains(expected), "{partial}");
    }
    assert!(!partial.contains("format.py · Removed"));
    assert!(!partial.contains("− CAP-001"));
    let extended = report(
        demo.command(&example_path("package-changes/demo.sh"))
            .arg(TEST_BINARY)
            .output()
            .unwrap(),
    );
    assert!(extended.contains("Compact report"));
    assert!(extended.contains("Verbose report"));
    assert!(extended.contains("Zorki exit status: 1 (expected partial coverage)"));
    demo.assert_isolated();
}

#[test]
fn json_writes_a_single_original_report_and_preserves_a_partial_exit() {
    let demo = Demo::new();
    let output = demo.run("json");
    assert!(output.starts_with('{') && output.ends_with("}\n"));
    assert_eq!(output.lines().count(), 1);
    let evidence: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(evidence["kind"], "zorki.inspect");
    assert_eq!(evidence["schema_version"], 1);
    assert_eq!(evidence["coverage"]["status"], "complete");
    assert_eq!(evidence["summary"]["bodies_reviewed"], 1);
    assert_eq!(evidence["summary"]["scripts_inspected"], 1);
    assert_eq!(evidence["summary"]["findings"], 0);
    assert_eq!(evidence["summary"]["observed_capabilities"], 1);
    let locations = &evidence["capabilities"][0]["code"]["locations"];
    assert_eq!(locations[0]["path"], "scripts/format.py");
    assert_eq!(locations[0]["first_line"], 2);

    let binary = demo.stub("printf '%s\\n' '{\"test\":true}'\nexit 1");
    let result = demo
        .command(&example_path("demo.sh"))
        .arg("json")
        .arg(binary)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert_eq!(result.stdout, b"{\"test\":true}\n");
    assert!(result.stderr.is_empty());
    demo.assert_isolated();
}

#[test]
fn help_and_usage_errors_do_not_start_discovery() {
    let demo = Demo::new();
    let checkout = demo.outside.temp.0.join("checkout without binary");
    let examples = checkout.join("examples");
    fs::create_dir_all(&examples).unwrap();
    for script in ["demo.sh", "demo-support.sh"] {
        fs::copy(example_path(script), examples.join(script)).unwrap();
    }
    let tools = demo.outside.project.join("tools");
    fs::rename(
        demo.stub("printf '%s\\n' 'unexpected binary from PATH'"),
        tools.join("zorki"),
    )
    .unwrap();
    let launcher = examples.join("demo.sh");
    let command = || {
        let mut command = demo.command(&launcher);
        command.env("PATH", format!("{}:/usr/bin:/bin", tools.display()));
        command
    };
    let help = report(command().output().unwrap());
    assert_eq!(help, report(command().arg("--help").output().unwrap()));
    for name in [
        "changes",
        "inspect",
        "network",
        "copies",
        "inventory",
        "mcp",
        "partial",
        "json",
        "explain",
    ] {
        assert!(
            help.lines()
                .any(|line| line.split_whitespace().next() == Some(name))
        );
    }
    for (name, message) in [
        ("unexpected", "Unknown example"),
        ("", "Unknown example"),
        ("changes", "cargo build --release --locked"),
    ] {
        let output = command().arg(name).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(failure(output).contains(message));
    }
    demo.assert_isolated();
}

#[test]
fn partial_propagates_unexpected_cli_failures_and_cleans_up() {
    let demo = Demo::new();
    for exit in [1, 7] {
        let binary = demo.stub(&format!(
            r#"
if [ "$1" = snapshot ]; then exit 0; fi
printf '%s\n' 'synthetic CLI failure' >&2
exit {exit}"#
        ));
        let result = demo
            .command(&example_path("demo.sh"))
            .arg("partial")
            .arg(binary)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(exit));
        assert!(failure(result).contains("synthetic CLI failure"));
        demo.assert_isolated();
    }
}

#[test]
fn runner_terminates_the_blocked_cli_before_removing_the_workspace() {
    check_runner_termination("");
}

#[test]
fn runner_forces_termination_when_the_cli_ignores_sigterm() {
    check_runner_termination("trap '' TERM");
}

fn check_runner_termination(signal_setup: &str) {
    use rustix::io::Errno;
    use rustix::process::{Pid, Signal, kill_process, test_kill_process};

    let demo = Demo::new();
    let binary = demo.stub(&format!(
        r#"
{signal_setup}
IFS= read -r ready || exit 91
printf '%s\n' "$$" > "$TMPDIR/child-ready"
IFS= read -r line"#,
    ));
    let mut launcher = demo
        .command(&example_path("demo.sh"))
        .arg("json")
        .arg(binary)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    launcher
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"ready\n")
        .unwrap();
    let cli = poll_until_ready(|| {
        let workspace = fs::read_dir(&demo.temporary).ok()?.next()?.ok()?.path();
        let pid = fs::read_to_string(workspace.join("child-ready")).ok()?;
        Pid::from_raw(pid.trim().parse().ok()?)
    })
    .unwrap_or_else(|| {
        drop(launcher.stdin.take());
        let _ = launcher.kill();
        launcher.wait().unwrap();
        panic!("the CLI did not receive the open input pipe");
    });

    kill_process(Pid::from_child(&launcher), Signal::TERM).unwrap();
    let status = poll_until_ready(|| launcher.try_wait().unwrap());
    let cli_state = test_kill_process(cli);
    if cli_state.is_ok() {
        let _ = kill_process(cli, Signal::KILL);
    }
    if status.is_none() {
        let _ = launcher.kill();
        launcher.wait().unwrap();
    }

    assert_eq!(
        status.and_then(|status| status.code()),
        Some(143),
        "the launcher must stop with stdin still open"
    );
    assert_eq!(cli_state, Err(Errno::SRCH), "the CLI must be reaped");
    demo.assert_isolated();
}

fn poll_until_ready<T>(mut check: impl FnMut() -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(result) = check() {
            return Some(result);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    None
}
