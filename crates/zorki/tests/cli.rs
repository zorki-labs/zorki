// This suite starts the CLI as a child process.
#![cfg(any(unix, windows))]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

const EXPECTED: &str = include_str!("../../../examples/codex/expected-diff.txt");
const CONFIG_SIZE_LIMIT: u64 = zorki_core::MAX_INPUT_BYTES as u64;
const LOCAL_CODEX: &[u8] = br#"
[mcp_servers.shared]
command = "synthetic_command_secret"
enabled_tools = ["items.read"]
"#;
const LOCAL_CURSOR: &[u8] = br#"{
  "mcpServers": {"shared": {"url": "https://example.invalid/synthetic_endpoint_secret"}}
}"#;
const LOCAL_CLAUDE: &[u8] = br#"{
  "mcpServers": {"shared": {"type": "sse", "url": "https://example.invalid/synthetic_endpoint_secret"}},
  "projects": {"/synthetic/private/path": {"mcpServers": {"project_only_secret": {}}}}
}"#;

#[test]
fn discovery_reports_empty_home_and_distinct_section_states() {
    let temp = TempDir::new();
    let output = report(temp.list().output().unwrap());
    assert!(output.starts_with("ZORKI | local discovery"));
    assert_eq!(output.matches("File not found").count(), 3);
    for path in [
        "~/.codex/config.toml",
        "~/.cursor/mcp.json",
        "~/.claude.json",
    ] {
        assert!(output.contains(path));
    }
    assert!(output.contains("zorki demo"));
    assert!(!output.contains("issues.update"));

    temp.write(".cursor/mcp.json", br#"{"mcpServers": {}}"#);
    temp.write(".claude.json", br#"{"projects": {}}"#);
    let output = report(temp.list().output().unwrap());
    assert!(output.contains("Section mcpServers is empty"));
    assert!(output.contains("Section mcpServers absent"));
}

#[test]
fn discovery_keeps_matching_names_separate_and_redacts_values() {
    let temp = TempDir::new();
    temp.write(".codex/config.toml", LOCAL_CODEX);
    temp.write(".cursor/mcp.json", LOCAL_CURSOR);
    temp.write(".claude.json", LOCAL_CLAUDE);
    temp.write(".env", b"unrelated_file_secret");
    let output = report(temp.list().output().unwrap());
    for text in [
        "Codex | ~/.codex/config.toml",
        "Cursor | ~/.cursor/mcp.json",
        "Claude Code | ~/.claude.json",
        "mcp_servers.shared [enabled by default, stdio, explicit allow list]",
        "\"items.read\" [allow-listed] | enabled_tools",
        "mcpServers[\"shared\"] [enablement unknown, remote (protocol unspecified), no explicit tool list]",
        "mcpServers[\"shared\"] [enablement unknown, SSE, no explicit tool list]",
    ] {
        assert!(output.contains(text), "{text}");
    }
    assert!(!output.contains("_secret"));
    assert!(!output.contains("/synthetic/private/path"));
    assert!(!output.contains(temp.0.to_str().unwrap()));
    assert!(!output.contains("Changes ("));
}

#[test]
fn redirected_discovery_requires_explicit_consent() {
    let temp = TempDir::new();
    temp.write(".codex/config.toml", LOCAL_CODEX);
    let error = failure(temp.zorki().output().unwrap());
    assert!(error.contains("--allow-redirected-output"));
    assert!(!error.contains("shared"));
    assert!(!error.contains("items.read"));
    let output = report(temp.list().output().unwrap());
    assert!(output.contains("items.read"));
}

#[test]
fn json_server_keys_escape_bidi_controls_in_reports_and_warnings() {
    let temp = TempDir::new();
    temp.write(
        ".cursor/mcp.json",
        br#"{"mcpServers":{"direction\u202enoise\u2066mark\u200fend\u061c":{"args":[],"command":"synthetic"}}}"#,
    );
    let output = report(temp.list().output().unwrap());
    assert_eq!(
        output
            .matches(r#"mcpServers["direction\u202Enoise\u2066mark\u200Fend\u061C"]"#)
            .count(),
        2
    );
    for character in ['\u{202e}', '\u{2066}', '\u{200f}', '\u{061c}'] {
        assert!(!output.contains(character));
    }
}

#[test]
fn discovery_uses_only_custom_codex_home_and_continues_after_bad_inputs() {
    let temp = TempDir::new();
    temp.write(".codex/config.toml", LOCAL_CODEX);
    let custom = temp.write(
        "custom/config.toml",
        b"[mcp_servers.custom]\nurl = 'https://example.invalid'",
    );
    temp.write(
        ".cursor/mcp.json",
        br#"{"mcpServers":"synthetic_private_value"#,
    );
    let large = temp.write(".claude.json", b"");
    fs::File::options()
        .write(true)
        .open(large)
        .unwrap()
        .set_len(CONFIG_SIZE_LIMIT + 1)
        .unwrap();
    let output = report(
        temp.list()
            .env("CODEX_HOME", custom.parent().unwrap())
            .output()
            .unwrap(),
    );
    assert!(output.contains("$CODEX_HOME/config.toml"));
    assert!(output.contains("mcp_servers.custom"));
    assert!(output.contains("invalid JSON at line"));
    assert!(output.contains("File exceeds the 1 MiB limit"));
    for text in [
        "~/.codex/config.toml",
        "mcp_servers.shared",
        "synthetic_private_value",
        temp.0.to_str().unwrap(),
    ] {
        assert!(!output.contains(text), "{text}");
    }
    let output = report(
        temp.list()
            .env("CODEX_HOME", temp.0.join("missing"))
            .output()
            .unwrap(),
    );
    let lines: Vec<_> = output.lines().collect();
    assert!(lines.windows(2).any(|pair| {
        pair[0].ends_with("$CODEX_HOME/config.toml") && pair[1].trim() == "File not found"
    }));
    assert!(!output.contains("mcp_servers.shared"));
}

#[test]
#[cfg(unix)]
fn discovery_skips_links_and_special_files() {
    use std::os::unix::fs::symlink;

    let temp = TempDir::new();
    let codex = temp.write("other/codex/config.toml", LOCAL_CODEX);
    symlink(codex.parent().unwrap(), temp.0.join(".codex")).unwrap();
    let cursor = temp.write("elsewhere.json", LOCAL_CURSOR);
    fs::create_dir(temp.0.join(".cursor")).unwrap();
    symlink(&cursor, temp.0.join(".cursor/mcp.json")).unwrap();
    rustix::fs::mkfifoat(
        rustix::fs::CWD,
        temp.0.join(".claude.json"),
        rustix::fs::Mode::RUSR,
    )
    .unwrap();
    let output = report(temp.list().output().unwrap());
    assert_eq!(
        output
            .matches("Skipped a link or non-regular configuration path")
            .count(),
        3
    );
    assert!(!output.contains("shared"));

    fs::remove_file(temp.0.join(".cursor/mcp.json")).unwrap();
    fs::hard_link(cursor, temp.0.join(".cursor/mcp.json")).unwrap();
    let output = report(temp.list().output().unwrap());
    assert_eq!(
        output
            .matches("Skipped a link or non-regular configuration path")
            .count(),
        3
    );
}

#[test]
fn manual_commands_and_demo_do_not_add_discovered_sources() {
    let temp = TempDir::new();
    temp.write(".codex/config.toml", LOCAL_CODEX);
    temp.write(".cursor/mcp.json", LOCAL_CURSOR);
    temp.write(".claude.json", LOCAL_CLAUDE);
    let before = example("before.toml");
    let after = example("after.toml");
    for result in [
        temp.zorki().args(["demo"]).output(),
        temp.zorki().args(["demo", "mcp"]).output(),
        temp.zorki().arg("scan").arg(&after).output(),
        temp.zorki().arg("diff").args([before, after]).output(),
    ] {
        let output = report(result.unwrap());
        assert!(!output.contains("local discovery"));
        assert!(!output.contains("shared"));
    }
}

#[test]
fn argument_errors_omit_paths_and_control_characters() {
    let extra_path = "/synthetic-private-dir/extra\u{1b}[31m\n.toml";
    let result = zorki()
        .arg("scan")
        .arg(example("before.toml"))
        .arg(extra_path)
        .output()
        .unwrap();

    assert_eq!(result.status.code(), Some(2));
    let stderr = failure(result);
    assert!(!stderr.contains("synthetic-private-dir"));
    assert!(!stderr.contains('\u{1b}'));
    assert!(stderr.contains("unexpected argument"));
    assert!(stderr.contains("zorki --help"));
}

#[test]
fn clap_help_and_version_remain_available() {
    let help = zorki().args(["diff", "--help"]).output().unwrap();
    assert!(help.status.success());
    assert!(help.stderr.is_empty());
    assert!(
        String::from_utf8(help.stdout)
            .unwrap()
            .contains("zorki diff")
    );

    let version = zorki().arg("--version").output().unwrap();
    assert!(version.status.success());
    assert!(version.stderr.is_empty());
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim_end(),
        concat!("zorki ", env!("CARGO_PKG_VERSION"))
    );
}

fn zorki() -> Command {
    Command::new(env!("CARGO_BIN_EXE_zorki"))
}

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/codex")
        .join(name)
}

#[test]
fn embedded_mcp_demo_marks_its_sources() {
    let result = zorki().args(["demo", "mcp"]).output().unwrap();
    assert!(result.status.success());
    assert!(result.stderr.is_empty());
    let stdout = String::from_utf8(result.stdout).unwrap();
    assert!(stdout.starts_with("ZORKI | built-in demo"));
    assert!(stdout.contains("mcp_servers.docs [disabled"));
    assert!(stdout.contains("Changes (1)"));
    assert!(stdout.contains("+ \"issues.update\" | added to the allow list"));
}

#[test]
fn selected_diff_matches_the_reference() {
    let result = zorki()
        .arg("diff")
        .arg(example("before.toml"))
        .arg(example("after.toml"))
        .output()
        .unwrap();
    assert!(result.status.success());
    assert!(result.stderr.is_empty());
    assert_eq!(String::from_utf8(result.stdout).unwrap(), EXPECTED);
}

#[test]
fn selected_json_formats_use_their_own_transport_and_evidence() {
    let temp = TempDir::new();
    let cursor = temp.write("mcp.json", LOCAL_CURSOR);
    let claude = temp.write(".claude.json", LOCAL_CLAUDE);
    let custom = temp.write("saved.json", LOCAL_CLAUDE);

    for (path, args, assistant, transport) in [
        (&cursor, &[][..], "Cursor", "remote (protocol unspecified)"),
        (&claude, &[][..], "Claude Code", "SSE"),
        (
            &custom,
            &["--format", "claude-code"][..],
            "Claude Code",
            "SSE",
        ),
    ] {
        let output = report(zorki().arg("scan").arg(path).args(args).output().unwrap());
        assert!(output.contains(&format!("| {assistant} mcpServers")));
        assert!(output.contains(&format!(
            "mcpServers[\"shared\"] [enablement unknown, {transport}"
        )));
        assert!(!output.contains("synthetic_endpoint_secret"));
        assert!(!output.contains("project_only_secret"));
        assert!(!output.contains("mcp_servers"));
    }

    let output = failure(zorki().arg("scan").arg(&custom).output().unwrap());
    assert!(output.contains("Use --format"));
    let output = failure(
        zorki()
            .arg("diff")
            .args([&cursor, &claude])
            .output()
            .unwrap(),
    );
    assert!(output.contains("source formats do not match"));

    let before = temp.write("old.json", br#"{"mcpServers":{}}"#);
    let output = report(
        zorki()
            .arg("diff")
            .args([&before, &custom])
            .args(["--format", "claude-code"])
            .output()
            .unwrap(),
    );
    assert!(output.contains("  mcpServers[\"shared\"]\n    + server added"));
    assert!(!output.contains("enabled_tools"));
    assert!(!output.contains("disabled_tools"));
}

#[test]
fn claude_code_transport_diff_cites_the_type_key() {
    let temp = TempDir::new();
    let before = temp.write(
        "before.json",
        br#"{"mcpServers":{"docs":{"type":"sse","url":"https://example.invalid/synthetic_endpoint"}}}"#,
    );
    let after = temp.write(
        "after.json",
        br#"{"mcpServers":{"docs":{"type":"http","url":"https://example.invalid/synthetic_endpoint"}}}"#,
    );
    let output = report(
        zorki()
            .arg("diff")
            .args([before, after])
            .args(["--format", "claude-code"])
            .output()
            .unwrap(),
    );
    let (_, changes) = output.split_once("Changes (1)").unwrap();
    assert!(
        changes.contains(
            "Before \"before.json\" | mcpServers[\"docs\"] SSE (mcpServers[\"docs\"].type)"
        )
    );
    assert!(changes.contains(
        "After \"after.json\" | mcpServers[\"docs\"] streamable HTTP (mcpServers[\"docs\"].type)"
    ));
    assert!(!changes.contains(".url"));
    assert!(!output.contains("synthetic_endpoint"));
}

#[test]
#[cfg(unix)]
fn backslash_in_a_unix_filename_does_not_select_cursor() {
    let temp = TempDir::new();
    let file = temp.write(r"backup\mcp.json", LOCAL_CURSOR);
    let output = failure(zorki().arg("scan").arg(&file).output().unwrap());
    assert!(output.contains("Use --format"));
    let output = report(
        zorki()
            .args(["scan", "--format", "cursor"])
            .arg(&file)
            .output()
            .unwrap(),
    );
    assert!(output.contains("Cursor mcpServers"));
}

#[test]
fn scan_uses_only_selected_file_and_excludes_sensitive_fields() {
    let temp = TempDir::new();
    let path = temp.write(
        "own.toml",
        br#"
[mcp_servers."own\u001b[31m"]
command = "synthetic_command_secret"
args = ["synthetic_argument_secret"]
env = { SYNTHETIC_VAR = "synthetic_env_secret" }
enabled_tools = ["own\nread"]
[mcp_servers.http]
url = "https://example.invalid/synthetic_url_secret"
http_headers = { Authorization = "synthetic_header_secret" }
"#,
    );
    let result = zorki().arg("scan").arg(path).output().unwrap();
    assert!(result.status.success());
    assert!(result.stderr.is_empty());
    let stdout = String::from_utf8(result.stdout).unwrap();
    assert!(stdout.starts_with("ZORKI | configuration scan"));
    assert!(!stdout.contains("tracker"));
    assert!(!stdout.contains("_secret"));
    assert!(!stdout.contains('\u{1b}'));
    assert!(stdout.contains("own\\u{1b}[31m"));
    assert!(stdout.contains("own\\nread"));
    assert!(stdout.contains("streamable HTTP"));
    assert!(stdout.contains("stdio"));
}

#[test]
fn overlapping_rules_remain_excluded_in_diff() {
    let temp = TempDir::new();
    let before = temp.write(
        "a.toml",
        br#"
[mcp_servers.tracker]
command = "placeholder"
enabled_tools = ["read"]
disabled_tools = ["write"]
"#,
    );
    let after = temp.write(
        "b.toml",
        br#"
[mcp_servers.tracker]
command = "placeholder"
enabled_tools = ["read", "write", "list"]
disabled_tools = ["write"]
"#,
    );
    let result = zorki().arg("diff").arg(before).arg(after).output().unwrap();
    assert!(result.status.success());
    let stdout = String::from_utf8(result.stdout).unwrap();
    assert!(stdout.contains("Changes (2)"));
    assert!(stdout.contains("~ \"write\" | allow-listed and excluded by deny list"));
    assert!(stdout.contains("mcp_servers.tracker.disabled_tools = [\"write\"]"));
}

#[test]
fn failed_snapshot_produces_diagnostic_and_no_report() {
    let temp = TempDir::new();
    let invalid = temp.write("invalid.toml", b"url = \"synthetic_secret");
    let result = zorki()
        .arg("diff")
        .arg(example("before.toml"))
        .arg(invalid)
        .output()
        .unwrap();
    let stderr = failure(result);
    assert!(stderr.contains("after source \"invalid.toml\": invalid TOML at byte"));
    assert!(!stderr.contains("synthetic_secret"));
    assert!(!stderr.contains(temp.0.to_str().unwrap()));
}

#[test]
fn missing_and_oversized_files_fail_safely() {
    let temp = TempDir::new();
    let missing = temp.0.join("missing.toml");
    let result = zorki().arg("scan").arg(missing).output().unwrap();
    assert!(failure(result).contains("could not read file"));

    let large = temp.0.join("large.toml");
    fs::File::create(&large)
        .unwrap()
        .set_len(CONFIG_SIZE_LIMIT + 1)
        .unwrap();
    let result = zorki().arg("scan").arg(large).output().unwrap();
    assert!(failure(result).contains("input exceeds 1048576 bytes"));

    let result = zorki().arg("scan").arg(&temp.0).output().unwrap();
    assert!(failure(result).contains("select a regular file"));
}

fn failure(result: Output) -> String {
    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
    String::from_utf8(result.stderr).unwrap()
}

fn report(result: Output) -> String {
    assert!(result.status.success());
    assert!(result.stderr.is_empty());
    String::from_utf8(result.stdout).unwrap()
}

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        Self::try_new_in(&std::env::temp_dir(), &fs::DirBuilder::new())
            .expect("could not create fixture directory")
    }

    fn try_new_in(directory: &Path, builder: &fs::DirBuilder) -> std::io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let directory = directory.canonicalize()?;
        loop {
            let path = directory.join(format!(
                "zorki-tmp-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
    }

    fn write(&self, name: &str, data: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, data).unwrap();
        path
    }

    fn zorki(&self) -> Command {
        let mut command = zorki();
        command
            .current_dir(&self.0)
            .env("HOME", &self.0)
            .env("USERPROFILE", &self.0)
            .env_remove("CODEX_HOME");
        command
    }

    fn with_consent(&self) -> Command {
        let mut command = self.zorki();
        command.arg("--allow-redirected-output");
        command
    }

    fn list(&self) -> Command {
        let mut command = self.with_consent();
        command.arg("list");
        command
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[path = "inventory/cases.rs"]
mod inventory;

#[path = "review/cases.rs"]
mod review;

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[path = "snapshot/cases.rs"]
mod snapshot;

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
#[path = "snapshot/unsupported.rs"]
mod snapshot_unsupported;

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[path = "snapshot/coverage.rs"]
mod snapshot_coverage;

#[path = "packages/cases.rs"]
mod packages;

#[path = "inspect/cases.rs"]
mod inspect;

#[path = "commands/cases.rs"]
mod commands;

mod support;

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[path = "package_changes/cases.rs"]
mod package_changes;

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[path = "examples/cases.rs"]
mod examples;
