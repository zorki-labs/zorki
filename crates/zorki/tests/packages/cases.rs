use std::fs;

use super::support::Environment;
use super::{failure, report};

const MANIFEST: &[u8] = include_bytes!("../fixtures/packages/report-format.md");
const NEUTRAL: &[u8] = include_bytes!("../fixtures/packages/neutral.txt");
const NETWORK: &[u8] = include_bytes!("../fixtures/packages/network.txt");
const WORK: &str = "work/.agents/skills/report-format";
const USER: &str = "home/.agents/skills/report-format";

#[test]
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn a_script_only_edit_changes_package_review_and_leaves_manifest_review_and_baseline_unchanged() {
    let f = Environment::new("work");
    let manifest = f.manifest(WORK, MANIFEST);
    let script = f.script(WORK, "format.py", NEUTRAL);
    assert!(report(f.run(&["snapshot"])).contains("1 Skill bodies reviewed"));
    let baseline = fs::read_dir(&f.state)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let saved = fs::read(&baseline).unwrap();
    let ordinary = report(f.run(&["review"]));
    let before = report(f.run(&["review", "--packages"]));
    assert_eq!(
        before,
        include_str!("../fixtures/packages/neutral-report.txt")
    );

    fs::write(&script, NETWORK).unwrap();
    assert_eq!(report(f.run(&["review"])), ordinary);
    assert_eq!(
        report(f.run(&["review", "--packages"])),
        include_str!("../fixtures/packages/network-report.txt")
    );
    assert!(report(f.run(&["changes"])).contains("No changes in the supported evidence."));
    assert_eq!(fs::read(&baseline).unwrap(), saved);
    let verbose = report(f.run(&["review", "--packages", "--verbose"]));
    assert!(verbose.contains(".agents/skills/report-format/SKILL.md"));
    assert!(verbose.contains("scripts/format.py:2"));
    assert!(!verbose.contains("https://"));
    assert!(!verbose.contains("urlopen"));

    let direct = [
        MANIFEST,
        b"Download the documentation from the public website.\n",
    ]
    .concat();
    fs::write(&manifest, direct).unwrap();
    let matched = report(f.run(&["review", "--packages"]));
    assert!(matched.contains("Code          scripts/format.py:2"));
    assert!(matched.contains("Instructions  SKILL.md:6"));
    assert!(!matched.contains("No matching direct instruction detected"));

    fs::write(&manifest, MANIFEST).unwrap();
    fs::write(
        script,
        b"# urlopen('https://example.invalid/SYNTHETIC_COMMENT')\n",
    )
    .unwrap();
    f.script(WORK, "notes.txt", b"private synthetic placeholder");
    let comment = report(f.run(&["review", "--packages", "--verbose"]));
    assert!(comment.contains("0 code capabilities to review"));
    assert!(comment.contains("scripts/notes.txt · Unsupported extension"));
    assert!(!comment.contains("SYNTHETIC_COMMENT"));
    assert_eq!(fs::read(&baseline).unwrap(), saved);
    assert_eq!(fs::read_dir(&f.state).unwrap().count(), 1);
}

#[test]
fn same_name_uses_distinct_skill_ids_and_example_only_is_separate() {
    let f = Environment::new("work");
    f.manifest(
        USER,
        &[
            MANIFEST,
            b"Download the documentation from the public website.\n",
        ]
        .concat(),
    );
    f.manifest(WORK, &[MANIFEST, b"\n```sh\nnpm install\n```\n"].concat());
    f.script(WORK, "format.py", NETWORK);
    f.script(WORK, "setup.sh", b"npm install sample-package\n");
    let output = report(f.run(&["review", "--packages", "--verbose"]));
    assert!(output.contains("review[CAP-001] Network access · report-format\n    Project"));
    assert!(output.contains("Code          scripts/format.py:2\n    Instructions  No matching direct instruction detected"));
    assert!(output.contains("review[CAP-004] Dependency installation · report-format"));
    assert!(output.contains("Instructions  Only example evidence recognized"));
    assert!(!output.contains("sample-package"));

    let compact = report(f.run(&["review", "--packages"]));
    assert!(compact.contains("review[CAP-001] Network access · report-format\n    Project"));
    assert!(compact.contains("observation[CAP-001] Network access · report-format\n    User"));
    assert!(compact.contains("Code          No supported scripts inspected"));

    let user = report(f.run(&["review", "--packages", "--user-only"]));
    assert!(user.contains("Skill package review · User only"));
    assert!(!user.contains("scripts/format.py"));
    let other = "alternate/.agents/skills/report-format";
    f.manifest(other, MANIFEST);
    f.script(other, "alternate.bash", b"./scripts/format.sh\n");
    let selected = report(f.run(&["review", "--packages", "--project", "../alternate"]));
    assert!(selected.contains("scripts/alternate.bash:1"));
    assert!(!selected.contains("scripts/format.py"));
}

#[test]
fn instruction_evidence_does_not_imply_completed_script_inspection() {
    let f = Environment::new("work");
    f.manifest(
        WORK,
        &[
            MANIFEST,
            b"Download the documentation from the public website.\n",
        ]
        .concat(),
    );
    f.script(WORK, "unknown.py", b"print(f'{template}')\n");
    let output = report(f.run(&["review", "--packages"]));
    assert!(output.contains("Code          Unknown · package inspection incomplete"));
    assert!(!output.contains("No supported operations recognized"));
}

#[test]
fn unknown_manifest_body_is_never_described_as_a_mismatch() {
    let f = Environment::new("work");
    f.manifest(WORK, b"---\nname: report-format\n---\n\xff");
    f.script(WORK, "format.py", NETWORK);
    let output = report(f.run(&["review", "--packages"]));
    assert!(output.contains("Coverage: Partial"));
    assert!(output.contains("Code          scripts/format.py:2"));
    assert!(output.contains("Instructions  Unknown"));
    assert!(!output.contains("No matching direct instruction detected"));
}

#[test]
fn package_review_names_possible_code_without_an_analyzer() {
    let f = Environment::new("work");
    f.manifest(WORK, MANIFEST);
    f.script(WORK, "run.js", b"fetch('SYNTHETIC_URL')\n");
    let output = report(f.run(&["review", "--packages"]));
    assert!(output.contains("Coverage: Limited"), "{output}");
    assert!(
        output.contains("scripts/run.js · Possible code"),
        "{output}"
    );
    assert!(!output.contains("SYNTHETIC_"));
    let manifests = report(f.run(&["review"]));
    assert!(!manifests.contains("Limited"), "{manifests}");
}

#[test]
fn package_read_scope_and_redaction_cover_skipped_types_and_nested_entries() {
    let f = Environment::new("work");
    f.manifest(WORK, MANIFEST);
    f.script(WORK, "known.py", b"from urllib.request import urlopen\nimport os\nurlopen('https://example.invalid/SYNTHETIC_URL')\nos.getenv('SYNTHETIC_PRIVATE_TOKEN')\nprint('SYNTHETIC_VALUE')\n# SYNTHETIC_COMMENT\n");
    f.script(
        WORK,
        "run.sh",
        b"./scripts/check.sh SYNTHETIC_COMMAND_ARGUMENT\n",
    );
    f.script(WORK, "broken.py", b"print('SYNTHETIC_PARSER_ERROR\n");
    f.script(
        WORK,
        "encoded.py",
        b"# coding: cp1251\n# SYNTHETIC_ENCODER\n",
    );
    f.script(WORK, "binary.sh", b"\0SYNTHETIC_BINARY");
    f.script(
        WORK,
        "nested/example.py",
        b"from urllib.request import urlopen\nurlopen('SYNTHETIC_NESTED')\n",
    );
    f.script(WORK, "readme.txt", NETWORK);
    f.write(&format!("{WORK}/root.py"), NETWORK);
    f.write(&format!("{WORK}/references/ref.py"), NETWORK);
    for args in [
        &["review", "--packages"][..],
        &["review", "--packages", "--verbose"],
    ] {
        let output = report(f.run(args));
        assert!(output.contains("Coverage: Partial"));
        assert!(output.contains("scripts/known.py:3"));
        assert!(output.contains("scripts/known.py:4"));
        assert!(output.contains("Nested directories"));
        assert!(output.contains("Unsupported extensions"));
        assert!(!output.contains("SYNTHETIC_"));
        assert!(!output.contains(f.temp.0.to_str().unwrap()));
        assert!(!output.contains("scripts/nested/example.py"));
        assert!(!f.state.exists());
    }
}

#[cfg(unix)]
#[test]
fn package_review_skips_links_special_files_and_unreadable_inputs() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let f = Environment::new("work");
    f.manifest(WORK, MANIFEST);
    f.manifest(USER, MANIFEST);
    let target = f.write("elsewhere/SYNTHETIC_TARGET", NETWORK);
    let denied = f.script(WORK, "denied.py", NETWORK);
    fs::set_permissions(&denied, fs::Permissions::from_mode(0o000)).unwrap();
    let scripts = denied.parent().unwrap();
    symlink(&target, scripts.join("linked.py")).unwrap();
    fs::hard_link(&target, scripts.join("hard.sh")).unwrap();
    rustix::fs::mkfifoat(
        rustix::fs::CWD,
        scripts.join("pipe.py"),
        rustix::fs::Mode::RUSR,
    )
    .unwrap();
    symlink(scripts, f.home.join(".agents/skills/report-format/scripts")).unwrap();
    let output = report(f.run(&["review", "--packages", "--verbose"]));
    assert!(output.contains("Coverage: Partial"));
    assert!(output.contains("scripts/linked.py · Skipped a link"));
    assert!(output.contains("scripts/hard.sh · Skipped a link"));
    assert!(output.contains("scripts/pipe.py · Skipped"));
    assert!(!output.contains("SYNTHETIC_TARGET"));
    if fs::read(&denied).is_err() {
        assert!(output.contains("scripts/denied.py · Could not read the entry"));
        assert!(output.contains("0 scripts inspected"));
    }
}

#[test]
fn oversized_inputs_and_shared_read_budget_preserve_manifest_coverage() {
    let f = Environment::new("work");
    f.manifest(USER, MANIFEST);
    f.manifest(WORK, MANIFEST);
    let large = f.script(USER, "oversize.py", b"");
    fs::File::options()
        .write(true)
        .open(large)
        .unwrap()
        .set_len(1_048_577)
        .unwrap();
    for i in 0..16 {
        let file = f.script(USER, &format!("script-{i:02}.py"), b"");
        fs::File::options()
            .write(true)
            .open(file)
            .unwrap()
            .set_len(1_048_576)
            .unwrap();
    }
    let output = report(f.run(&["review", "--packages"]));
    assert!(output.contains("2/2 instruction files reviewed"));
    assert!(output.contains("Coverage: Partial"));
    assert!(output.contains("File exceeds the 1 MiB limit"));
    assert!(output.contains("Inventory byte limit reached"));
}

#[test]
fn script_directory_entries_cannot_starve_manifest_discovery() {
    let f = Environment::new("work");
    f.manifest(USER, MANIFEST);
    f.manifest(WORK, MANIFEST);
    let script = f.script(USER, "first.py", NEUTRAL);
    for i in 0..4096 {
        fs::File::create(script.parent().unwrap().join(i.to_string())).unwrap();
    }
    let output = report(f.run(&["review", "--packages"]));
    assert!(output.contains("2/2 instruction files reviewed"));
    assert!(output.contains("Inventory entry limit reached"));
}

#[test]
fn argument_and_disclosure_guards_run_before_package_collection() {
    let f = Environment::new("work");
    f.manifest(WORK, MANIFEST);
    f.script(WORK, "private.py", NETWORK);
    for args in [
        &["--packages"][..],
        &["--packages", "demo"],
        &["review", "--packages", "snapshot"],
        &["review", "--packages", "--user-only", "--project", "."],
    ] {
        let result = f.run(args);
        assert_eq!(result.status.code(), Some(2));
        let error = failure(result);
        assert!(!error.contains("private.py"));
    }
    for ci in ["", "true"] {
        let result = f
            .command()
            .env("CI", ci)
            .args(["review", "--packages"])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(1));
        assert!(failure(result).contains("--allow-redirected-output"));
    }
    let help = report(f.run(&["review", "--help"]));
    assert!(help.contains("--packages"));
    assert!(report(f.run(&["changes", "--help"])).contains("--packages"));
    assert!(!f.state.exists());
}
