use std::fs;
use std::path::Path;
use std::process::Output;

use super::{TempDir, failure, report};

const MANIFEST: &[u8] = include_bytes!("../fixtures/packages/report-format.md");
const NETWORK: &[u8] = include_bytes!("../fixtures/packages/network.txt");

fn check(fixture: &TempDir, path: impl AsRef<Path>, options: &[&str]) -> Output {
    fixture
        .with_consent()
        .arg("check")
        .arg(path.as_ref())
        .args(options)
        .env_remove("CI")
        .output()
        .unwrap()
}

fn check_ci(fixture: &TempDir, status: i32) -> String {
    check_ci_at(fixture, ".", status)
}

fn check_ci_at(fixture: &TempDir, directory: &str, status: i32) -> String {
    let result = fixture
        .zorki()
        .args(["check", directory, "--ci"])
        .env("CI", "true")
        .env("PATH", "")
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(status), "{result:?}");
    assert!(result.stderr.is_empty(), "{result:?}");
    String::from_utf8(result.stdout).unwrap()
}

#[test]
fn oversized_manifest_has_one_gap_in_either_selection() {
    let fixture = TempDir::new();
    let directory = ".agents/skills/PRIVATE_large";
    fixture.write(
        &format!("{directory}/SKILL.md"),
        &vec![b'a'; zorki_core::MAX_INPUT_BYTES + 1],
    );

    let direct = check_ci_at(&fixture, directory, 42);
    assert_eq!(direct, check_ci(&fixture, 42));
    for (label, value) in [
        ("Skills selected", "1"),
        ("Instruction files reviewed", "0"),
        ("Scripts inspected", "0"),
        ("Coverage gaps", "1"),
        ("Input limit reached", "1"),
        ("Unavailable script directories", "1"),
        ("Result", "Partial"),
    ] {
        assert_row(&direct, label, value);
    }

    fixture.write(&format!("{directory}/scripts/PRIVATE_skipped.py"), NETWORK);
    fixture.write(".agents/skills/report-format/SKILL.md", MANIFEST);
    fixture.write(".agents/skills/report-format/scripts/format.py", NETWORK);
    let mixed = check_ci(&fixture, 42);
    assert_row(&mixed, "Skills selected", "2");
    assert_row(&mixed, "Instruction files reviewed", "1");
    assert_row(&mixed, "Scripts inspected", "1");
    assert_row(&mixed, "Coverage gaps", "1");
    assert_row(&mixed, "CAP-001 Network access", "1");
    assert_row(&mixed, "Unavailable script directories", "1");
    assert_eq!(direct, check_ci_at(&fixture, directory, 42));
    assert!(!mixed.contains("PRIVATE_"));

    for (target, reviewed) in [(".", "1/2"), (directory, "0/1")] {
        let output = partial(check(&fixture, target, &[]));
        assert!(
            output.contains(&format!("{reviewed} instruction file")),
            "{output}"
        );
        assert!(
            output.contains("Scripts skipped because the manifest was unavailable"),
            "{output}"
        );
    }
    let inspect = fixture
        .with_consent()
        .args(["inspect", directory, "--json"])
        .output()
        .unwrap();
    assert_eq!(inspect.status.code(), Some(1));
    assert!(inspect.stdout.is_empty());
    assert!(String::from_utf8_lossy(&inspect.stderr).contains("File exceeds the 1 MiB limit"));

    fixture.write(".mcp.json", b"{");
    let independent = check_ci(&fixture, 42);
    assert_row(&independent, "Coverage gaps", "2");
    assert_row(&independent, "Invalid MCP configuration", "1");
}

fn assert_row(output: &str, label: &str, value: &str) {
    assert!(
        output.lines().any(|line| line
            .trim_start()
            .strip_prefix(label)
            .is_some_and(|rest| rest.starts_with(' ') && rest.trim() == value)),
        "Expected {label} = {value} in:\n{output}"
    );
}

fn partial(result: Output) -> String {
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stderr.is_empty(), "{:?}", result.stderr);
    let output = String::from_utf8(result.stdout).unwrap();
    assert!(output.contains("Coverage: Partial"), "{output}");
    assert!(
        !output.contains("No supported project inputs found"),
        "{output}"
    );
    output
}

#[test]
fn standalone_skill_has_the_same_observed_capability_as_inspect() {
    let fixture = TempDir::new();
    let script = fixture.write("package with spaces/scripts/format.py", NETWORK);
    let package = script.parent().unwrap().parent().unwrap();
    fixture.write("package with spaces/SKILL.md", MANIFEST);
    let project = report(check(&fixture, "package with spaces", &[]));
    let inspect = report(
        fixture
            .with_consent()
            .arg("inspect")
            .arg(package)
            .output()
            .unwrap(),
    );
    for output in [project.as_str(), inspect.as_str()] {
        for expected in [
            "Coverage: Complete",
            "review[CAP-001]",
            "scripts/format.py:2",
            "No matching direct instruction detected",
            "zorki explain CAP-001",
        ] {
            assert!(output.contains(expected), "{expected}: {output}");
        }
    }
    assert!(project.contains("0 security findings · 1 capability observation"));
    assert!(project.contains("0 in SKILL.md · 1 in code"));
    assert!(inspect.contains("0 security findings · 1 code capability to review"));
    assert!(project.contains("Scope: selected directory only"));
    assert!(!project.contains("package with spaces"));
}

#[test]
fn root_and_project_skills_keep_identity_and_attribute_nested_code_once() {
    let fixture = TempDir::new();
    fixture.write("SKILL.md", MANIFEST);
    fixture.write("scripts/format.py", NETWORK);
    fixture.write(
        ".agents/skills/report-format/SKILL.md",
        b"---\nname: report-format\n---\nSummarize synthetic text.\n",
    );
    fixture.write(
        ".agents/skills/report-format/scripts/other.sh",
        b"#!/bin/sh\ncurl https://example.invalid\n",
    );
    fixture.write(
        ".agents/skills/report-format/templates/helper.js",
        b"synthetic unread code",
    );
    fixture.write(
        ".claude/skills/summarize/SKILL.md",
        b"---\nname: summarize\n---\nSummarize locally.\n",
    );
    fixture.write(
        ".cursor/skills/annotate/SKILL.md",
        b"---\nname: annotate\n---\nAnnotate locally.\n",
    );
    fixture.write(
        ".agents/skills/no-manifest/nested/SKILL.md",
        b"synthetic decoy content",
    );
    let output = report(check(&fixture, ".", &[]));
    assert!(output.contains("Coverage: Limited"), "{output}");
    assert!(
        output.contains("4/4 instruction files reviewed · 2 scripts inspected"),
        "{output}"
    );
    assert!(output.contains("finding[SKL-003]"), "{output}");
    assert_eq!(output.matches("review[CAP-001]").count(), 2, "{output}");
    assert_eq!(output.matches("templates/helper.js").count(), 1, "{output}");
    assert!(
        !output.contains(".agents/skills/report-format/scripts/other.sh"),
        "{output}"
    );
    assert!(!output.contains("synthetic unread code"), "{output}");
    assert_eq!(output, report(check(&fixture, ".", &[])));
    let ci = check_ci(&fixture, 0);
    assert_row(&ci, "Skills selected", "4");
    assert_row(&ci, "Security findings", "1");
    assert_row(&ci, "CAP-001 Network access", "2");
    assert_row(&ci, "Possible code listed by name", "1");
    assert_row(&ci, "Result", "Limited");
}

#[test]
fn empty_project_ignores_nonproject_discovery_and_state() {
    let fixture = TempDir::new();
    fixture.write("ancestor/.agents/skills/ancestor/SKILL.md", MANIFEST);
    fixture.write("ancestor/selected/unrelated/deep/SKILL.md", MANIFEST);
    fixture.write("ancestor/selected/.codex/skills/ignored/SKILL.md", MANIFEST);
    fixture.write("ancestor/selected/.claude.json", super::LOCAL_CLAUDE);
    fixture.write(
        "ancestor/selected/skills-lock.json",
        b"invalid lock contents",
    );
    fixture.write(
        "ancestor/sibling/.cursor/skills/neighbor/SKILL.md",
        MANIFEST,
    );
    let output = report(check(&fixture, "ancestor/selected", &[]));
    assert!(
        output.contains("No supported project inputs found"),
        "{output}"
    );
    assert!(output.contains("Coverage: Complete"), "{output}");
    assert!(output.contains("zorki demo"), "{output}");
    for decoy in ["ancestor/", "neighbor", ".claude.json", "skills-lock.json"] {
        assert!(!output.contains(decoy), "{output}");
    }
}

#[test]
fn selected_home_still_uses_only_project_locations() {
    let fixture = TempDir::new();
    let home = fixture.write("home/.agents/skills/report-format/SKILL.md", MANIFEST);
    let home = home.ancestors().nth(4).unwrap();
    fixture.write("home/.codex/skills/home-only/SKILL.md", MANIFEST);
    fixture.write("override/skills/override-only/SKILL.md", MANIFEST);
    let output = report(
        fixture
            .with_consent()
            .args(["check", "-v"])
            .arg(home)
            .env("HOME", home)
            .env("USERPROFILE", home)
            .env("CODEX_HOME", fixture.0.join("override"))
            .output()
            .unwrap(),
    );
    assert!(output.contains("1/1 instruction file reviewed"), "{output}");
    assert!(
        output.contains(".agents/skills/report-format/SKILL.md"),
        "{output}"
    );
    assert!(!output.contains("home-only"), "{output}");
    assert!(!output.contains("override-only"), "{output}");
}

#[test]
fn project_mcp_reads_all_three_formats_without_projecting_values_or_defaults() {
    let fixture = TempDir::new();
    fixture.write(
        ".codex/config.toml",
        br#"[mcp_servers.tool]
command = "SYNTHETIC_LAUNCHER"
enabled = false
enabled_tools = ["SYNTHETIC_TOOL"]
"#,
    );
    fixture.write(
        ".cursor/mcp.json",
        br#"{"mcpServers":{"tool":{"url":"https://example.invalid/${env:SYNTHETIC_ENV}"}}}"#,
    );
    fixture.write(
        ".mcp.json",
        br#"{"mcpServers":{"tool":{"type":"sse","url":"https://example.invalid/SYNTHETIC_ENDPOINT"}}}"#,
    );
    let output = report(check(&fixture, ".", &[]));
    for expected in [
        "Coverage: Complete",
        "0/0 instruction files reviewed",
        "3 MCP declarations · 3 configuration files parsed",
        ".codex/config.toml · Codex",
        ".cursor/mcp.json · Cursor",
        ".mcp.json · Claude Code",
        "mcp_servers.tool · stdio",
        "mcpServers[\"tool\"] · remote",
        "mcpServers[\"tool\"] · SSE",
    ] {
        assert!(output.contains(expected), "{expected}: {output}");
    }
    for excluded in [
        "SYNTHETIC_",
        "example.invalid",
        "enabled",
        "No supported project inputs",
    ] {
        assert!(!output.contains(excluded), "{output}");
    }
    let ci = check_ci(&fixture, 0);
    assert_row(&ci, "MCP declarations", "3");
    assert_row(&ci, "MCP configuration files parsed", "3");
    assert_row(&ci, "Result", "Complete");
}

#[test]
fn invalid_optional_inputs_preserve_independent_evidence_and_safe_diagnostics() {
    let fixture = TempDir::new();
    fixture.write("SKILL.md", b"---\nname: SYNTHETIC_BAD_MANIFEST");
    fixture.write(
        ".mcp.json",
        br#"{"mcpServers":{"SYNTHETIC_BAD_MCP":{"type":99}}}"#,
    );
    fixture.write(".cursor/mcp.json", br#"{"mcpServers":{"incomplete":{}}}"#);
    fixture.write(".agents/skills/report-format/SKILL.md", MANIFEST);
    fixture.write(".agents/skills/report-format/scripts/format.py", NETWORK);
    let detailed = partial(check(&fixture, ".", &["-v"]));
    assert!(
        detailed.contains("1/2 instruction files reviewed"),
        "{detailed}"
    );
    assert!(detailed.contains("review[CAP-001]"), "{detailed}");
    assert!(detailed.contains("Invalid MCP configuration"), "{detailed}");
    assert!(
        detailed.contains("declares neither command nor url"),
        "{detailed}"
    );
    assert!(!detailed.contains("SYNTHETIC_BAD"), "{detailed}");
    let quiet = partial(check(&fixture, ".", &["--quiet"]));
    let counts = quiet.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        counts.contains("1 MCP input unavailable · 1 MCP warning"),
        "{quiet}"
    );
    assert!(!quiet.contains("format.py"), "{quiet}");
}

#[cfg(unix)]
#[test]
fn linked_inputs_are_partial_and_independent_project_inputs_survive() {
    use std::os::unix::fs::symlink;

    let fixture = TempDir::new();
    let target = fixture.write("outside/PRIVATE_TARGET/SKILL.md", MANIFEST);
    let manifest = fixture.write("selected/.agents/skills/report-format/SKILL.md", MANIFEST);
    fixture.write(
        "selected/.agents/skills/report-format/scripts/format.py",
        NETWORK,
    );
    symlink(&target, fixture.0.join("selected/SKILL.md")).unwrap();
    symlink(
        target.parent().unwrap(),
        manifest.parent().unwrap().with_file_name("linked"),
    )
    .unwrap();
    let output = partial(check(&fixture, "selected", &[]));
    assert!(output.contains("1/1 instruction file reviewed"), "{output}");
    assert!(output.contains("SKILL.md · Skipped a link"), "{output}");
    assert!(
        output.contains(".agents/skills/linked · Skipped a link"),
        "{output}"
    );
    assert!(output.contains("review[CAP-001]"), "{output}");
    assert!(!output.contains("PRIVATE_TARGET"), "{output}");
}

#[test]
fn configurations_and_packages_share_the_byte_limit() {
    let fixture = TempDir::new();
    let mut script = NETWORK.to_vec();
    script.resize(zorki_core::MAX_INPUT_BYTES, b' ');
    let mut configuration = br#"{"mcpServers":{"project":{"command":"placeholder"}}}"#.to_vec();
    configuration.resize(zorki_core::MAX_INPUT_BYTES, b' ');
    fixture.write(".mcp.json", &configuration);
    for index in 0..15 {
        let path = format!(".agents/skills/package-{index:02}");
        fixture.write(
            &format!("{path}/SKILL.md"),
            b"---\nname: fixture\n---\nFormat locally.\n",
        );
        fixture.write(&format!("{path}/scripts/format.py"), &script);
    }
    let output = partial(check(&fixture, ".", &[]));
    assert!(output.contains("Inventory byte limit reached"), "{output}");
    assert!(output.contains("review[CAP-001]"), "{output}");
}

#[test]
fn entry_exhaustion_keeps_prior_results_and_marks_coverage_partial() {
    let fixture = TempDir::new();
    fixture.write(".agents/skills/report-format/SKILL.md", MANIFEST);
    fixture.write(".agents/skills/report-format/scripts/format.py", NETWORK);
    let root = fixture.0.join(".claude/skills");
    fs::create_dir_all(&root).unwrap();
    for index in 0..4096 {
        fs::write(root.join(index.to_string()), []).unwrap();
    }
    let output = partial(check(&fixture, ".", &[]));
    assert!(output.contains("Inventory entry limit reached"), "{output}");
    assert!(output.contains("review[CAP-001]"), "{output}");
    let ci = check_ci(&fixture, 42);
    assert_row(&ci, "CAP-001 Network access", "1");
    assert_row(&ci, "Result", "Partial");
}

#[test]
fn invalid_arguments_and_consent_precede_opening_the_selected_root() {
    let fixture = TempDir::new();
    for args in [
        vec!["check"],
        vec!["check", "PRIVATE_missing", "."],
        vec!["check", "PRIVATE_missing", "--json"],
        vec!["check", "PRIVATE_missing", "--project", "."],
        vec!["check", "PRIVATE_missing", "-v", "--quiet"],
        vec!["check", "PRIVATE_missing", "--ci", "-v"],
        vec!["check", "PRIVATE_missing", "--ci", "-vv"],
        vec!["--quiet", "check", "PRIVATE_missing", "--ci"],
        vec!["check", "PRIVATE_missing", "--ci", "--color=always"],
        vec!["check", "PRIVATE_missing", "--ci", "--json"],
        vec!["inspect", "PRIVATE_missing", "--ci"],
    ] {
        let result = fixture.zorki().args(&args).output().unwrap();
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        assert!(result.stdout.is_empty(), "{args:?}");
        assert!(
            !String::from_utf8(result.stderr)
                .unwrap()
                .contains("PRIVATE_")
        );
    }
    let refusal = failure(
        fixture
            .zorki()
            .args(["check", "PRIVATE_missing", "--quiet"])
            .output()
            .unwrap(),
    );
    assert!(refusal.contains("--allow-redirected-output"));
    assert!(!refusal.contains("Selected project directory"));
    let unavailable = failure(check(&fixture, "PRIVATE_missing", &[]));
    assert!(unavailable.contains("Selected project directory · Not found"));
    assert!(!unavailable.contains("PRIVATE_"));
    let unavailable = fixture
        .zorki()
        .args(["check", "PRIVATE_missing", "--ci"])
        .output()
        .unwrap();
    assert_eq!(unavailable.status.code(), Some(1));
    assert_row(
        &String::from_utf8(unavailable.stdout).unwrap(),
        "Result",
        "Failed",
    );
    assert_eq!(
        unavailable.stderr,
        b"zorki: selected project directory unavailable.\n"
    );
}

#[test]
fn ci_distinguishes_empty_readable_mcp_and_mcp_coverage_gaps() {
    let fixture = TempDir::new();
    let empty = check_ci(&fixture, 0);
    assert_row(&empty, "Result", "Empty");
    assert_row(&empty, "Coverage gaps", "0");

    fixture.write(".mcp.json", br#"{"mcpServers":{},"PRIVATE_OPTION":true}"#);
    let readable = check_ci(&fixture, 0);
    assert_row(&readable, "Result", "Complete");
    assert_row(&readable, "MCP configuration files parsed", "1");
    assert_row(&readable, "MCP declarations", "0");
    assert_row(&readable, "Coverage gaps", "0");

    fixture.write(".mcp.json", br#"{"mcpServers":{"PRIVATE_SERVER":{}}}"#);
    let unresolved = check_ci(&fixture, 42);
    assert_row(&unresolved, "Result", "Partial");
    assert_row(&unresolved, "MCP declarations", "1");
    assert_row(&unresolved, "Coverage gaps", "1");
    assert_row(&unresolved, "Unresolved MCP transport", "1");
    assert!(!unresolved.contains("PRIVATE_"));

    fixture.write(".mcp.json", br#"{"mcpServers":{"PRIVATE_MALFORMED"#);
    let invalid = check_ci(&fixture, 42);
    assert_row(&invalid, "Skills selected", "0");
    assert_row(&invalid, "MCP configuration files parsed", "0");
    assert_row(&invalid, "Coverage gaps", "1");
    assert_row(&invalid, "Invalid MCP configuration", "1");
    assert_row(&invalid, "Result", "Partial");
    assert!(!invalid.contains("PRIVATE_"));
    let human = partial(check(&fixture, ".", &[]));
    assert!(human.contains("0 configuration files parsed"), "{human}");
}

#[test]
fn ci_counts_an_interrupted_auxiliary_listing_independently() {
    let fixture = TempDir::new();
    fixture.write("SKILL.md", MANIFEST);
    fixture.write("scripts/format.py", NETWORK);
    for index in 0..4096 {
        fixture.write(&format!("resources/resource-{index}.txt"), b"");
    }
    let ci = check_ci(&fixture, 42);
    assert_row(&ci, "Instruction files reviewed", "1");
    assert_row(&ci, "Scripts inspected", "1");
    assert_row(&ci, "Coverage gaps", "1");
    assert_row(&ci, "Input limit reached", "1");
    assert_row(&ci, "Result", "Partial");
}

#[test]
fn hard_linked_project_configuration_is_not_read() {
    let fixture = TempDir::new();
    let outside = fixture.write("outside/PRIVATE_CONFIG.json", super::LOCAL_CLAUDE);
    fs::create_dir(fixture.0.join("selected")).unwrap();
    fs::hard_link(outside, fixture.0.join("selected/.mcp.json")).unwrap();
    let output = partial(check(&fixture, "selected", &[]));
    assert!(
        output.contains(".mcp.json · Claude Code · Skipped a link"),
        "{output}"
    );
    assert!(output.contains("0 MCP declarations"), "{output}");
    assert!(!output.contains("PRIVATE_CONFIG"), "{output}");
}

#[test]
fn auxiliary_name_listing_does_not_spend_the_budget_before_primary_inputs() {
    let fixture = TempDir::new();
    for package in [
        ".",
        ".agents/skills/report-format",
        ".claude/skills/report-format",
    ] {
        fixture.write(&format!("{package}/SKILL.md"), MANIFEST);
        fixture.write(&format!("{package}/scripts/format.py"), NETWORK);
    }
    let templates = fixture.0.join(".agents/skills/report-format/templates");
    fs::create_dir(&templates).unwrap();
    for index in 0..4096 {
        fs::write(templates.join(format!("{index:04}.js")), []).unwrap();
    }

    let output = partial(check(&fixture, ".", &[]));
    assert!(
        output.contains("3/3 instruction files reviewed · 3 scripts inspected"),
        "{output}"
    );
    assert_eq!(output.matches("review[CAP-001]").count(), 3, "{output}");
    assert!(
        output.contains("Files outside scripts/ were not fully listed"),
        "{output}"
    );
    assert!(output.contains("Inventory entry limit reached"), "{output}");
}

#[test]
fn root_metadata_uses_the_selected_package_identity_and_fallback() {
    let fixture = TempDir::new();
    fixture.write(
        "test/SKILL.md",
        b"---\nname: test\ndescription: Hello world.\n---\n",
    );
    let verbose = report(check(&fixture, "test", &["-v"]));
    assert!(!verbose.contains("Declared name differs"), "{verbose}");
    let quiet = report(check(&fixture, "test", &["--quiet"]));
    assert!(quiet.contains("0 metadata warnings"), "{quiet}");

    fixture.write("test/SKILL.md", b"---\ndescription: Hello world.\n---\n");
    fixture.write(
        "test/.agents/skills/different/SKILL.md",
        b"---\nname: nested\ndescription: Hello world.\n---\n",
    );
    let verbose = report(check(&fixture, "test", &["-v"]));
    assert!(
        verbose.contains("Name missing. Using Unnamed Skill."),
        "{verbose}"
    );
    assert!(!verbose.contains("Using directory name"), "{verbose}");
    assert_eq!(
        verbose.matches("Declared name differs").count(),
        1,
        "{verbose}"
    );
    assert!(
        verbose.contains(".agents/skills/different/SKILL.md"),
        "{verbose}"
    );
}

#[test]
fn project_observation_totals_match_inspect_for_instruction_and_code_evidence() {
    let fixture = TempDir::new();
    fixture.write(
        "SKILL.md",
        b"---\nname: formatter\ndescription: Read documentation.\n---\nDownload the documentation from https://example.invalid/docs.\n",
    );
    for code in [false, true] {
        if code {
            fixture.write("scripts/format.py", NETWORK);
        }
        let output = report(check(&fixture, ".", &[]));
        assert!(
            output.contains("0 security findings · 1 capability observation"),
            "{output}"
        );
        let evidence = format!("1 in SKILL.md · {} in code", usize::from(code));
        assert!(output.contains(&evidence), "{output}");
        let inspected = report(
            fixture
                .with_consent()
                .args(["inspect", ".", "--json"])
                .output()
                .unwrap(),
        );
        let inspected: serde_json::Value = serde_json::from_str(&inspected).unwrap();
        assert_eq!(inspected["summary"]["observed_capabilities"], 1);
    }
}

#[test]
fn ambiguous_code_is_counted_separately_even_when_instructions_match() {
    let fixture = TempDir::new();
    fixture.write("SKILL.md", MANIFEST);
    fixture.write(
        "scripts/get.py",
        b"try:\n    import requests\nexcept ImportError:\n    requests = None\nrequests.get('https://example.invalid')\n",
    );
    let only_candidate = report(check(&fixture, ".", &["--quiet"]));
    assert!(
        only_candidate.contains("0 capability observations"),
        "{only_candidate}"
    );
    assert!(
        only_candidate.contains("0 in code · 1 ambiguous candidate"),
        "{only_candidate}"
    );
    let ci = check_ci(&fixture, 0);
    assert_row(&ci, "Capability observations", "0");
    assert_row(&ci, "Ambiguous candidates", "1");
    assert!(!ci.contains("CAP-001"));

    fixture.write(
        "SKILL.md",
        b"---\nname: formatter\n---\nDownload the documentation from https://example.invalid/docs.\n",
    );
    let observed_instructions = report(check(&fixture, ".", &["--quiet"]));
    assert!(
        observed_instructions.contains("1 capability observation"),
        "{observed_instructions}"
    );
    assert!(
        observed_instructions.contains("1 in SKILL.md · 0 in code · 1 ambiguous candidate"),
        "{observed_instructions}"
    );
    let ci = check_ci(&fixture, 0);
    assert_row(&ci, "CAP-001 Network access", "1");
    assert_row(&ci, "Capability observations", "1");
    assert_row(&ci, "Ambiguous candidates", "1");
}
