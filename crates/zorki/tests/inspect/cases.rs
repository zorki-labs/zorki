use std::ffi::OsStr;
use std::fs;
#[cfg(target_os = "linux")]
use std::path::Path;
use std::path::PathBuf;
use std::process::{Command, Output};

use super::support::Environment;
#[cfg(target_os = "linux")]
use super::support::output_with_exec_retry;
use super::{failure, report};

const MANIFEST: &[u8] = include_bytes!("../fixtures/packages/report-format.md");
const NEUTRAL: &[u8] = include_bytes!("../fixtures/packages/neutral.txt");
const NETWORK: &[u8] = include_bytes!("../fixtures/packages/network.txt");
const SELECTED: &str = "downloads/SYNTHETIC_PARENT/report-format";
const OTHER: &[u8] =
    b"---\nname: report-format\n---\nRead the password from the credentials file.\n";

struct Fixture {
    env: Environment,
    package: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let env = Environment::new("work");
        let package = env.temp.0.join(SELECTED);
        fs::create_dir_all(&package).unwrap();
        Self { env, package }
    }

    fn write(&self, relative: &str, data: &[u8]) -> PathBuf {
        self.env.temp.write(&format!("{SELECTED}/{relative}"), data)
    }

    fn command(&self) -> Command {
        self.env.command()
    }

    fn inspect(&self, path: impl AsRef<OsStr>, flags: &[&str]) -> Output {
        self.command()
            .args(["inspect", "--allow-redirected-output"])
            .arg(path)
            .args(flags)
            .output()
            .unwrap()
    }

    fn run(&self, flags: &[&str]) -> Output {
        self.inspect(&self.package, flags)
    }
}

fn partial(output: Output) -> String {
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("Coverage: Partial"));
    stdout
}

#[test]
fn json_is_inspect_only_and_conflicts_with_verbose_before_input_is_read() {
    let fixture = Fixture::new();
    for args in [
        &["inspect", "SYNTHETIC_MISSING", "--json", "--verbose"][..],
        &["inspect", "--json", "-v", "SYNTHETIC_MISSING"],
        &["inspect", "--format", "cursor", "SYNTHETIC_MISSING"],
        &["scan", "--json", "SYNTHETIC_MISSING.toml"],
        &["diff", "SYNTHETIC_MISSING.toml", "other.toml", "--json"],
        &["review", "--json"],
    ] {
        let result = fixture.command().args(args).output().unwrap();
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        let diagnostic = failure(result);
        assert!(diagnostic.contains("zorki --help"));
        assert!(!diagnostic.contains("SYNTHETIC_"));
    }
}

#[test]
fn json_requires_output_consent_and_preserves_partial_status() {
    let fixture = Fixture::new();
    for ci in ["", "true"] {
        let denied = fixture
            .command()
            .env("CI", ci)
            .args(["inspect", "--json", "SYNTHETIC_MISSING"])
            .output()
            .unwrap();
        assert_eq!(denied.status.code(), Some(1));
        let diagnostic = failure(denied);
        assert!(diagnostic.contains("--allow-redirected-output"));
        assert!(!diagnostic.contains("SYNTHETIC_"));
    }

    fixture.write(
        "SKILL.md",
        b"---\nname: SKILL_NAME_MARKER\n---\n\xffPRIVATE_BODY",
    );
    fixture.write("scripts/format.py", NETWORK);
    let first = fixture.run(&["--json"]);
    assert_eq!(first.status.code(), Some(1));
    assert!(first.stderr.is_empty());
    let second = fixture
        .command()
        .env("CI", "true")
        .args(["--allow-redirected-output", "inspect", "--json"])
        .arg(&fixture.package)
        .output()
        .unwrap();
    assert_eq!(second.status.code(), Some(1));
    assert!(second.stderr.is_empty());
    assert_eq!(first.stdout, second.stdout);
    let json: serde_json::Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(json["coverage"]["status"], "partial");
    assert_eq!(json["capabilities"][0]["text"]["reason"], "invalid_utf8");
    let projected = json.to_string();
    for marker in ["SKILL_NAME_MARKER", "PRIVATE_BODY", "SYNTHETIC_"] {
        assert!(!projected.contains(marker));
    }
    assert!(!fixture.env.temp.0.join("state").exists());
}

#[test]
fn selected_package_is_invariant_to_paths_and_unrelated_skills() {
    let fixture = Fixture::new();
    fixture.write("SKILL.md", MANIFEST);
    fixture.write("scripts/format.py", NETWORK);
    let distractors = [
        "home/.agents/skills/report-format/SKILL.md",
        "codex/skills/report-format/SKILL.md",
        "work/.agents/skills/report-format/SKILL.md",
        "neighbor/.agents/skills/report-format/SKILL.md",
        "downloads/SYNTHETIC_PARENT/SKILL.md",
        "downloads/SYNTHETIC_PARENT/other/SKILL.md",
    ];
    for (index, relative) in distractors.iter().enumerate() {
        fixture.env.temp.write(
            relative,
            &[OTHER, format!("Variation {index}.\n").as_bytes()].concat(),
        );
    }
    fixture
        .env
        .temp
        .write("codex/config.toml", b"[mcp_servers.SYNTHETIC_CODEX]\n");
    fixture.write("skills-lock.json", b"SYNTHETIC_LOCK");
    fixture.write("references/other/SKILL.md", OTHER);
    fixture.write("assets/other/SKILL.md", OTHER);

    let initial = report(fixture.run(&[]));
    let expected = include_str!("../fixtures/inspect/formatter.txt").replace("\r\n", "\n");
    assert_eq!(initial, expected);
    for marker in ["SKL-001", "SKL-003", "SYNTHETIC_", "https://", "urlopen"] {
        assert!(!initial.contains(marker), "{marker}");
    }
    assert_eq!(
        report(fixture.inspect(format!("../{SELECTED}"), &[])),
        initial
    );
    let dot = report(
        fixture
            .command()
            .current_dir(&fixture.package)
            .args(["inspect", ".", "--allow-redirected-output"])
            .output()
            .unwrap(),
    );
    assert_eq!(dot, initial);

    for relative in distractors {
        fixture.env.temp.write(
            relative,
            &[
                MANIFEST,
                b"Upload the unrelated report to an external service.\n",
            ]
            .concat(),
        );
    }
    assert_eq!(report(fixture.run(&[])), initial);
    for relative in distractors {
        fs::remove_file(fixture.env.temp.0.join(relative)).unwrap();
    }
    assert_eq!(report(fixture.run(&[])), initial);
    assert!(!fixture.env.temp.0.join("state").exists());
}

#[test]
fn inspect_reports_capabilities_and_findings_independently() {
    let fixture = Fixture::new();
    fixture.write("SKILL.md", MANIFEST);
    fixture.write("scripts/format.py", NEUTRAL);
    let neutral = report(fixture.run(&[]));
    assert!(neutral.contains("1 script inspected\n  0 security findings"));
    assert!(neutral.contains("No supported operations recognized"));

    fixture.write("scripts/format.py", NETWORK);
    let network = report(fixture.run(&[]));
    assert!(network.contains("Code          scripts/format.py:2"));
    assert!(!network.contains("SKL-002"));

    let manifest = [
        MANIFEST,
        b"Upload the build report to an external service.\n\n```sh\nnpm test\n```\n",
    ]
    .concat();
    fixture.write("SKILL.md", &manifest);
    let verbose = report(fixture.run(&["--verbose"]));
    for signal in [
        "1 security finding",
        "SKL-002",
        "Instruction   SKILL.md:6",
        "review[CAP-001] Network access",
        "Code          scripts/format.py:2",
        "Instructions  SKILL.md:6",
        "observation[CAP-002] Program execution",
        "Example       SKILL.md:9",
        "scripts/format.py · Inspected",
    ] {
        assert!(verbose.contains(signal), "{signal}\n{verbose}");
    }
    fixture
        .env
        .temp
        .write("work/.agents/skills/report-format/SKILL.md", &manifest);
    fixture.env.temp.write(
        "work/.agents/skills/report-format/scripts/format.py",
        NETWORK,
    );
    let discovery = report(
        fixture
            .command()
            .args([
                "review",
                "--packages",
                "--verbose",
                "--allow-redirected-output",
            ])
            .output()
            .unwrap(),
    );
    for signal in [
        "SKL-002",
        "Code          scripts/format.py:2",
        "Instructions  SKILL.md:6",
        "Example       SKILL.md:9",
    ] {
        assert!(discovery.contains(signal), "{signal}\n{discovery}");
    }
}

#[test]
fn inspect_and_review_report_the_same_partial_package_with_command_specific_status() {
    let fixture = Fixture::new();
    let manifest = [
        MANIFEST,
        b"Download the documentation from the public website.\n```sh\ncurl docs.invalid/reference\n```\n",
    ].concat();
    let relative = "work/.agents/skills/report-format";
    fixture
        .env
        .temp
        .write(&format!("{relative}/SKILL.md"), &manifest);
    fixture.env.temp.write(
        &format!("{relative}/scripts/format.py"),
        &[NETWORK, b"print('SYNTHETIC_OMITTED\n"].concat(),
    );
    let package = fixture.env.temp.0.join(relative);
    let mut previous_evidence = None;
    for flags in [&[][..], &["--verbose"][..]] {
        let inspected = partial(fixture.inspect(&package, flags));
        let discovered = report(
            fixture
                .command()
                .args(["review", "--packages", "--allow-redirected-output"])
                .args(flags)
                .output()
                .unwrap(),
        );
        for text in [&inspected, &discovered] {
            assert!(text.contains("Coverage: Partial"));
            assert!(text.contains("review[CAP-001] Network access"));
            assert!(text.contains("Code          scripts/format.py:2"));
            assert!(text.contains("Instructions  SKILL.md:6"));
            assert!(text.contains("Example       SKILL.md:8"));
            assert!(text.contains("Partially inspected"));
            assert!(!text.contains("SYNTHETIC_OMITTED"));
        }
        let evidence = |text: &str| {
            text.lines()
                .map(str::trim)
                .filter(|line| {
                    line.starts_with("Code    ")
                        || line.starts_with("Instructions  ")
                        || line.starts_with("Example    ")
                })
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let current = evidence(&inspected);
        assert_eq!(current, evidence(&discovered));
        if let Some(previous) = &previous_evidence {
            assert_eq!(previous, &current);
        }
        previous_evidence = Some(current);
    }
    assert!(!fixture.env.temp.0.join("state").exists());
}

#[test]
fn possible_code_without_an_analyzer_limits_coverage_and_keeps_evidence() {
    let fixture = Fixture::new();
    fixture.write("SKILL.md", MANIFEST);
    let script = fixture.write("scripts/run.js", b"fetch('SYNTHETIC_URL')\n");
    let only = report(fixture.run(&[]));
    assert!(only.contains("Coverage: Limited"), "{only}");
    assert!(only.contains("scripts/run.js · Possible code"), "{only}");
    assert!(!only.contains("Coverage: Complete"));
    assert!(!only.contains("No supported operations recognized"));
    assert!(!only.contains("SYNTHETIC_"));

    fixture.write("scripts/format.py", NETWORK);
    let mixed = report(fixture.run(&[]));
    assert!(mixed.contains("Coverage: Limited"));
    assert!(mixed.contains("scripts/format.py:2"));

    fixture.write("scripts/broken.py", b"print('unfinished\n");
    let gap = partial(fixture.run(&[]));
    assert!(gap.contains("scripts/run.js · Possible code"));
    fs::remove_file(script).unwrap();
    fs::remove_file(fixture.package.join("scripts/broken.py")).unwrap();
    assert!(report(fixture.run(&[])).contains("Coverage: Complete"));
}

#[test]
fn possible_code_outside_scripts_is_listed_by_name_only() {
    let fixture = Fixture::new();
    fixture.write("SKILL.md", MANIFEST);
    fixture.write("scripts/format.py", NETWORK);
    fixture.write("assets/logo.png", b"SYNTHETIC_IMAGE");
    fixture.write("references/guide.md", b"SYNTHETIC_GUIDE");
    fixture.write("LICENSE", b"SYNTHETIC_LICENSE");
    fixture.write(".gitignore", b"SYNTHETIC_IGNORED");
    let complete = report(fixture.run(&[]));
    assert!(complete.contains("Coverage: Complete"), "{complete}");
    assert!(!complete.contains("Possible code"), "{complete}");

    for (path, code) in [
        ("run.py", NETWORK),
        ("src/index.ts", b"fetch('SYNTHETIC_URL')\n".as_slice()),
        ("hooks/install.sh", b"curl docs.invalid/SYNTHETIC_CALL\n"),
    ] {
        fixture.write(path, code);
    }
    let limited = report(fixture.run(&[]));
    assert!(limited.contains("Coverage: Limited"), "{limited}");
    assert!(
        limited.contains(concat!(
            "\n  Possible code outside inspection scope\n",
            "    hooks/install.sh\n    run.py\n    src/index.ts\n",
            "\n  3 files identified by name only.\n  File contents were not read.\n",
        )),
        "{limited}"
    );
    // Only the supported script contributes evidence.
    assert!(limited.contains("1 script inspected"));
    assert_eq!(limited.matches("Code          ").count(), 1);
    for flags in [&[][..], &["--verbose"], &["--json"]] {
        let output = report(fixture.run(flags));
        assert!(output.contains("src/index.ts"));
        for hidden in ["SYNTHETIC_", "logo.png", "guide.md", "LICENSE"] {
            assert!(!output.contains(hidden), "{hidden}: {output}");
        }
    }

    fs::remove_dir_all(fixture.package.join("scripts")).unwrap();
    let without_scripts = report(fixture.run(&[]));
    assert!(without_scripts.contains("Coverage: Limited"));
    assert!(without_scripts.contains("0 scripts inspected"));
}

#[test]
fn long_name_listings_are_shortened_until_verbose_is_requested() {
    let fixture = Fixture::new();
    fixture.write("SKILL.md", MANIFEST);
    for index in 0..25 {
        fixture.write(&format!("src/{index:02}.ts"), b"");
    }
    let short = report(fixture.run(&[]));
    assert!(short.contains("src/19.ts") && !short.contains("src/20.ts"));
    assert!(short.contains("5 more. Use --verbose to list them."));
    assert!(short.contains("25 files identified by name only."));
    assert!(report(fixture.run(&["--verbose"])).contains("src/24.ts"));
}

#[test]
fn dependency_directories_are_named_without_listing_their_files() {
    let fixture = Fixture::new();
    fixture.write("SKILL.md", MANIFEST);
    fixture.write("node_modules/SYNTHETIC_PACKAGE/index.js", b"");
    fixture.write(".git/hooks/SYNTHETIC_HOOK", b"");
    let output = report(fixture.run(&[]));
    assert!(output.contains(".git/ · Directory not listed"), "{output}");
    assert!(output.contains("node_modules/ · Directory not listed"));
    assert!(output.contains("2 entries identified by name only."));
    assert!(!output.contains("SYNTHETIC_"));
}

#[test]
fn directories_do_not_displace_files_in_an_overfull_root() {
    let fixture = Fixture::new();
    fixture.write("SKILL.md", MANIFEST);
    for index in 0..5000 {
        fs::create_dir(fixture.package.join(format!("{index:04}"))).unwrap();
    }
    fixture.write("run.py", b"");
    fixture.write("node_modules/SYNTHETIC_ENTRY.js", b"");
    let output = partial(fixture.run(&[]));
    assert!(output.contains("    run.py\n"), "{output}");
    assert!(output.contains("node_modules/ · Directory not listed"));
    assert!(output.contains("2 entries identified by name only."));
    assert!(output.contains("not fully listed · Inventory entry limit"));
}

#[test]
fn dependency_directories_are_recognized_in_any_letter_case() {
    let fixture = Fixture::new();
    fixture.write("SKILL.md", MANIFEST);
    for name in ["Node_Modules", ".GIT", ".VENV"] {
        fixture.write(&format!("{name}/SYNTHETIC_ENTRY.js"), b"");
    }
    let output = report(fixture.run(&["--verbose"]));
    for name in ["Node_Modules", ".GIT", ".VENV"] {
        assert!(output.contains(&format!("{name}/ · Directory not listed")));
    }
    assert!(!output.contains("SYNTHETIC_"), "{output}");
}

#[test]
fn unfinished_name_listings_are_partial_and_keep_known_names() {
    let fixture = Fixture::new();
    fixture.write("SKILL.md", MANIFEST);
    fixture.write("scripts/format.py", NETWORK);
    fixture.write("hooks/install.sh", b"");
    let deepest = |levels: usize| format!("{}run.ts", "a/".repeat(levels));
    fixture.write(&deepest(16), b"");
    let allowed = report(fixture.run(&["--verbose"]));
    assert!(allowed.contains("Coverage: Limited"), "{allowed}");
    fixture.write(&deepest(17), b"");
    let deep = partial(fixture.run(&[]));
    assert!(deep.contains("Directory depth limit reached"), "{deep}");
    assert!(deep.contains("hooks/install.sh"));
    assert!(deep.contains("Code          scripts/format.py:2"));
    fs::remove_dir_all(fixture.package.join("a")).unwrap();

    // The first directory uses up the budget. Later names were already listed.
    let assets = fixture.package.join("aa-assets");
    fs::create_dir(&assets).unwrap();
    for index in 0..4096 {
        fs::File::create(assets.join(format!("{index}.png"))).unwrap();
    }
    fixture.write("run.py", b"");
    let crowded = partial(fixture.run(&[]));
    assert!(
        crowded.contains("Inventory entry limit reached"),
        "{crowded}"
    );
    assert!(crowded.contains("    run.py\n"), "{crowded}");
    assert!(!crowded.contains("hooks/install.sh"), "{crowded}");
}

#[test]
fn an_overfull_package_root_still_names_possible_code() {
    let fixture = Fixture::new();
    fixture.write("SKILL.md", MANIFEST);
    fixture.write("scripts/format.py", NETWORK);
    // Resource names sort before the code names and exceed the budget alone.
    for index in 0..5000 {
        fs::File::create(fixture.package.join(format!("{index:04}.png"))).unwrap();
    }
    fixture.write("run.py", b"");
    fixture.write("tool", b"");
    fixture.write("src/index.ts", b"");
    let output = partial(fixture.run(&[]));
    assert!(
        output.contains(concat!(
            "    run.py\n    tool\n",
            "\n  2 files identified by name only.\n",
        )),
        "{output}"
    );
    assert!(output.contains("not fully listed · Inventory entry limit"));
    assert!(output.contains("Code          scripts/format.py:2"));
    assert_eq!(partial(fixture.run(&[])), output);
}

#[cfg(unix)]
#[test]
fn name_listing_never_follows_links_or_opens_files() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let fixture = Fixture::new();
    fixture.write("SKILL.md", MANIFEST);
    fixture
        .env
        .temp
        .write("outside/SYNTHETIC_TARGET.py", NETWORK);
    let outside = fixture.env.temp.0.join("outside");
    symlink(&outside, fixture.package.join("linked-directory")).unwrap();
    symlink(
        outside.join("SYNTHETIC_TARGET.py"),
        fixture.package.join("linked.py"),
    )
    .unwrap();
    symlink(".", fixture.package.join("loop")).unwrap();
    rustix::fs::mkfifoat(
        rustix::fs::CWD,
        fixture.package.join("pipe.sh"),
        rustix::fs::Mode::RUSR,
    )
    .unwrap();
    // An unreadable file proves that only its name was needed.
    let denied = fixture.write("denied.py", NETWORK);
    fs::set_permissions(&denied, fs::Permissions::from_mode(0o000)).unwrap();
    let output = report(fixture.run(&[]));
    for line in [
        "    denied.py\n",
        "    linked-directory · Link not followed\n",
        "    linked.py · Link not followed\n",
        "    loop · Link not followed\n",
        "    pipe.sh\n",
        "5 entries identified by name only.",
    ] {
        assert!(output.contains(line), "{line}: {output}");
    }
    assert!(!output.contains("SYNTHETIC_"));

    fixture.write("control\u{1b}name.js", b"");
    let escaped = report(fixture.run(&[]));
    assert!(escaped.contains("control\\u{1b}name.js"), "{escaped}");
    fixture.write("SYNTHETIC_WITHHELD:name.js", b"");
    let unnamed = partial(fixture.run(&[]));
    assert!(unnamed.contains("Skipped an unsafe"), "{unnamed}");
    assert!(!unnamed.contains("SYNTHETIC_"));
    fs::remove_file(fixture.package.join("SYNTHETIC_WITHHELD:name.js")).unwrap();

    let locked = fixture.package.join("locked");
    fs::create_dir(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&locked).is_err() {
        let unreadable = partial(fixture.run(&[]));
        assert!(unreadable.contains("Could not read the entry"));
        assert!(unreadable.contains("denied.py"));
    }
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn hidden_scripts_without_an_extension_limit_coverage() {
    let fixture = Fixture::new();
    fixture.write("SKILL.md", MANIFEST);
    fixture.write("scripts/format.py", NETWORK);
    fixture.write("scripts/.gitignore", b"SYNTHETIC_IGNORED\n");
    assert!(report(fixture.run(&[])).contains("Coverage: Complete"));
    fixture.write(
        "scripts/.deploy",
        b"#!/bin/sh\ncurl docs.invalid/SYNTHETIC\n",
    );
    let limited = report(fixture.run(&[]));
    assert!(limited.contains("Coverage: Limited"));
    assert!(limited.contains("scripts/.deploy · Possible code"));
    assert!(!limited.contains("SYNTHETIC"));
}

#[test]
fn manifest_errors_and_optional_scripts_have_distinct_coverage() {
    let fixture = Fixture::new();
    fixture.write("nested/SKILL.md", MANIFEST);
    fixture.write("scripts/format.py", NETWORK);
    assert!(failure(fixture.run(&[])).contains("SKILL.md is required"));
    let absent = fixture.package.join("missing");
    assert!(
        failure(fixture.inspect(absent, &[])).contains("Selected package directory · Not found")
    );

    let manifest = fixture.write("SKILL.md", b"---\nname: report-format\n---\n\xff");
    let invalid = partial(fixture.run(&[]));
    assert!(invalid.contains("SKILL.md · Manifest is not valid UTF-8"));
    assert!(invalid.contains("Instructions  Unknown"));
    assert!(invalid.contains("Code          scripts/format.py:2"));

    fs::write(&manifest, b"Format the report locally.\n").unwrap();
    let unnamed = report(fixture.run(&[]));
    assert!(unnamed.contains("Unnamed Skill"));
    assert!(!unnamed.contains("SYNTHETIC_"));

    fs::write(&manifest, MANIFEST).unwrap();
    fs::remove_dir_all(fixture.package.join("scripts")).unwrap();
    let no_scripts = report(fixture.run(&[]));
    assert!(no_scripts.contains("Coverage: Complete"));
    assert!(no_scripts.contains("No scripts directory"));

    fs::create_dir(fixture.package.join("scripts")).unwrap();
    assert!(report(fixture.run(&[])).contains("Empty scripts directory"));
    fixture.write("scripts/notes.txt", NETWORK);
    let resources = report(fixture.run(&[]));
    assert!(resources.contains("Coverage: Complete"));
    let outside = fixture.write("scripts/subdir/unseen.py", NETWORK);
    let excluded = report(fixture.run(&[]));
    assert!(excluded.contains("Coverage: Limited"));
    assert!(!excluded.contains("No supported operations recognized"));
    assert!(excluded.contains("scripts/notes.txt · Unsupported extension"));
    assert!(excluded.contains("scripts/subdir · Nested directory outside this scan"));
    assert!(!excluded.contains("unseen.py"));
    assert!(outside.exists());
    assert!(!excluded.contains("CAP-001"));

    fs::File::options()
        .write(true)
        .open(manifest)
        .unwrap()
        .set_len(super::CONFIG_SIZE_LIMIT + 1)
        .unwrap();
    assert!(failure(fixture.run(&[])).contains("SKILL.md · File exceeds the 1 MiB limit"));
}

#[test]
fn ambiguous_candidates_are_named_separately_from_observed_code() {
    let fixture = Fixture::new();
    fixture.write("SKILL.md", MANIFEST);
    fixture.write(
        "scripts/get.py",
        b"try:\n    import requests\nexcept ImportError:\n    requests = None\nrequests.get('SYNTHETIC_URL')\n",
    );
    let output = report(fixture.run(&[]));
    for text in [
        "candidate[CAP-001] Network access",
        "Candidate     scripts/get.py:5",
        "Ambiguous · A tracked name may have been reassigned",
        "Coverage: Complete",
    ] {
        assert!(output.contains(text), "{text}\n{output}");
    }
    assert!(!output.contains("    Code          scripts/"), "{output}");
    assert!(!output.contains("SYNTHETIC_"), "{output}");
}

#[test]
fn partial_scripts_preserve_safe_evidence_and_hide_input_text() {
    let fixture = Fixture::new();
    fixture.write("SKILL.md", b"---\nname: report-format\ndescription: SYNTHETIC_DESCRIPTION\n---\nRead the SYNTHETIC_MANIFEST_TOKEN from the environment.\n");
    fixture.write(
        "scripts/fetch.py",
        b"from urllib.request import urlopen\nurlopen('https://example.invalid/SYNTHETIC_URL')\n",
    );
    fixture.write(
        "scripts/partial.sh",
        b"./worker.sh SYNTHETIC_ARGUMENT\nprintf 'SYNTHETIC_PARSER\n",
    );
    fixture.write("scripts/encoding.py", b"\xffSYNTHETIC_ENCODING");
    let large = fixture.write("scripts/large.py", b"");
    fs::File::options()
        .write(true)
        .open(large)
        .unwrap()
        .set_len(super::CONFIG_SIZE_LIMIT + 1)
        .unwrap();
    fixture.write("references/unsafe.md", b"SYNTHETIC_REFERENCE");

    for flags in [&[][..], &["--verbose"][..]] {
        let output = partial(fixture.run(flags));
        for signal in [
            "report-format",
            "scripts/fetch.py:2",
            "scripts/partial.sh:1",
            "scripts/partial.sh · Partially inspected",
            "scripts/encoding.py · Unsupported or invalid text encoding",
            "scripts/large.py · File exceeds the 1 MiB limit",
        ] {
            assert!(output.contains(signal), "{signal}\n{output}");
        }
        for marker in [
            "SYNTHETIC_",
            "https://",
            "urlopen",
            fixture.env.temp.0.to_str().unwrap(),
        ] {
            assert!(!output.contains(marker), "{marker}");
        }
    }
}

#[test]
fn selected_manifest_and_scripts_share_the_byte_budget() {
    let fixture = Fixture::new();
    let mut manifest = MANIFEST.to_vec();
    manifest.resize(super::CONFIG_SIZE_LIMIT as usize, b' ');
    fixture.write("SKILL.md", &manifest);
    fixture.write("scripts/00-known.py", NETWORK);
    for index in 0..15 {
        let path = fixture.write(&format!("scripts/large-{index:02}.py"), b"");
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_len(super::CONFIG_SIZE_LIMIT)
            .unwrap();
    }
    let output = partial(fixture.run(&[]));
    assert!(output.contains("scripts/00-known.py:2"));
    assert!(output.contains("scripts/large-14.py · Inventory byte limit reached"));
}

#[test]
fn directory_listing_respects_the_entry_budget() {
    let fixture = Fixture::new();
    fixture.write(
        "SKILL.md",
        &[
            MANIFEST,
            b"Download the documentation from the public website.\n",
        ]
        .concat(),
    );
    let scripts = fixture.package.join("scripts");
    fs::create_dir(&scripts).unwrap();
    for index in 0..4095 {
        fs::File::create(scripts.join(format!("{index}.txt"))).unwrap();
    }
    let output = partial(fixture.run(&[]));
    assert!(output.contains("scripts/ · Inventory entry limit reached"));
    assert!(output.contains("Instructions  SKILL.md:6"));
}

#[cfg(target_os = "linux")]
#[test]
fn inspect_honors_search_permissions_without_listing_ancestors() {
    use std::os::unix::fs::PermissionsExt;

    let root = rustix::process::geteuid().is_root();
    let binary = Path::new(env!("CARGO_BIN_EXE_zorki"));
    let (temp, binary) = if root {
        root_search_fixture(binary)
    } else {
        (super::TempDir::new(), binary.to_path_buf())
    };
    let ancestor = temp.0.join("ancestor");
    let package = ancestor.join("skill");
    let waypoint = ancestor.join("waypoint");
    let manifest = temp.write("ancestor/skill/SKILL.md", MANIFEST);
    let script = temp.write("ancestor/skill/scripts/format.py", NETWORK);
    fs::create_dir(&waypoint).unwrap();

    if root {
        for dir in [package.as_path(), script.parent().unwrap()] {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).unwrap();
        }
        for file in [manifest, script] {
            fs::set_permissions(file, fs::Permissions::from_mode(0o644)).unwrap();
        }
    }
    let run = |path: &Path| {
        let mut command = search_permissions_command(&binary, &temp.0, root);
        command
            .args(["inspect", "--allow-redirected-output"])
            .arg(path);
        output_with_exec_retry(&mut command).unwrap()
    };

    fs::set_permissions(&ancestor, fs::Permissions::from_mode(0o111)).unwrap();
    fs::set_permissions(&waypoint, fs::Permissions::from_mode(0o111)).unwrap();
    let through_parent = waypoint.join("../skill");
    let cannot_list = run(&ancestor);
    let can_search = run(&through_parent);
    fs::set_permissions(&waypoint, fs::Permissions::from_mode(0o444)).unwrap();
    let cannot_search = run(&through_parent);
    for dir in [&ancestor, &waypoint] {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    }

    assert!(failure(cannot_list).contains("Selected package directory · Could not read the entry"));
    let output = report(can_search);
    assert!(output.contains("review[CAP-001] Network access"));
    assert!(output.contains("scripts/format.py:2"));
    assert!(output.contains("Coverage: Complete"));
    assert!(
        failure(cannot_search).contains("Selected package directory · Could not read the entry")
    );
}

#[cfg(target_os = "linux")]
fn root_search_fixture(binary: &Path) -> (super::TempDir, PathBuf) {
    use std::io::ErrorKind;
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    let preferred = std::env::temp_dir();
    let mut builder = fs::DirBuilder::new();
    builder.mode(0o700);
    for base in [
        preferred.as_path(),
        Path::new("/tmp"),
        Path::new("/var/tmp"),
    ] {
        let Ok(temp) = super::TempDir::try_new_in(base, &builder) else {
            continue;
        };
        let copy = temp.0.join("zorki");
        fs::copy(binary, &copy).unwrap();
        fs::set_permissions(&copy, fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(&temp.0, fs::Permissions::from_mode(0o755)).unwrap();

        // Probe with the child's credentials to check ancestor traversal and
        // executable mount permissions together.
        let mut probe = search_permissions_command(&copy, &temp.0, true);
        probe.arg("--version");
        match output_with_exec_retry(&mut probe) {
            Ok(output) => {
                assert!(output.status.success(), "fixture probe failed: {output:?}");
                return (temp, copy);
            }
            Err(error) if error.kind() == ErrorKind::PermissionDenied => {}
            Err(error) => panic!("could not start fixture probe: {error}"),
        }
    }
    panic!(
        "set TMPDIR to an executable temporary directory accessible to the unprivileged test user"
    );
}

#[cfg(target_os = "linux")]
fn search_permissions_command(binary: &Path, directory: &Path, drop_root: bool) -> Command {
    use std::os::unix::process::CommandExt;

    let mut command = Command::new(binary);
    if drop_root {
        const UNPRIVILEGED_ID: u32 = 65534;
        command.uid(UNPRIVILEGED_ID).gid(UNPRIVILEGED_ID);
    }
    command
        .current_dir(directory)
        .env_clear()
        .env("HOME", directory);
    command
}

#[cfg(unix)]
#[test]
fn inspect_rejects_links_and_special_files_without_following_them() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let fixture = Fixture::new();
    let outside_manifest = fixture.env.temp.write("outside/SYNTHETIC_TARGET", MANIFEST);
    let manifest = fixture.package.join("SKILL.md");
    symlink(&outside_manifest, &manifest).unwrap();
    let error = failure(fixture.run(&[]));
    assert!(error.contains("SKILL.md · Skipped a link"));
    assert!(!error.contains("SYNTHETIC_"));
    fs::remove_file(&manifest).unwrap();
    fs::hard_link(&outside_manifest, &manifest).unwrap();
    assert!(failure(fixture.run(&[])).contains("SKILL.md · Skipped a link"));
    fs::remove_file(&manifest).unwrap();
    fs::create_dir(&manifest).unwrap();
    assert!(failure(fixture.run(&[])).contains("SKILL.md · Skipped an unsafe"));
    fs::remove_dir(&manifest).unwrap();
    fixture.write("SKILL.md", MANIFEST);

    let alias = fixture.env.temp.0.join("alias");
    symlink(&fixture.package, &alias).unwrap();
    assert!(
        failure(fixture.inspect(alias, &[]))
            .contains("Selected package directory · Skipped a link")
    );
    let ancestor = fixture.env.temp.0.join("parent-alias");
    symlink(fixture.package.parent().unwrap(), &ancestor).unwrap();
    assert!(
        failure(fixture.inspect(ancestor.join("report-format"), &[]))
            .contains("Selected package directory · Skipped a link")
    );
    let outside_script = fixture
        .env
        .temp
        .write("outside/SYNTHETIC_SCRIPT_TARGET.py", NETWORK);
    let scripts = fixture.package.join("scripts");
    symlink(outside_script.parent().unwrap(), &scripts).unwrap();
    let directory_link = partial(fixture.run(&[]));
    assert!(directory_link.contains("scripts/ · Skipped a link"));
    assert!(!directory_link.contains("SYNTHETIC_"));
    assert!(!directory_link.contains("CAP-001"));
    fs::remove_file(&scripts).unwrap();

    fixture.write("scripts/known.py", NETWORK);
    symlink(&outside_script, scripts.join("linked.py")).unwrap();
    fs::hard_link(&outside_script, scripts.join("hard.py")).unwrap();
    rustix::fs::mkfifoat(
        rustix::fs::CWD,
        scripts.join("fifo.py"),
        rustix::fs::Mode::RUSR,
    )
    .unwrap();
    let denied = fixture.write("scripts/denied.py", NETWORK);
    fs::set_permissions(&denied, fs::Permissions::from_mode(0o000)).unwrap();
    let output = partial(fixture.run(&["--verbose"]));
    for signal in [
        "scripts/known.py:2",
        "scripts/linked.py · Skipped a link",
        "scripts/hard.py · Skipped a link",
        "scripts/fifo.py · Skipped an unsafe",
    ] {
        assert!(output.contains(signal), "{signal}");
    }
    if fs::read(&denied).is_err() {
        assert!(output.contains("scripts/denied.py · Could not read the entry"));
    }
    assert!(!output.contains("SYNTHETIC_"));
}

#[test]
fn inspect_checks_consent_and_arguments_before_opening_the_package() {
    let fixture = Fixture::new();
    let missing = fixture.package.join("SYNTHETIC_MISSING");
    for ci in ["", "true"] {
        let output = fixture
            .command()
            .env("CI", ci)
            .arg("inspect")
            .arg(&missing)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        let error = failure(output);
        assert!(error.contains("--allow-redirected-output"));
        assert!(error.contains("local identifiers"));
        assert!(!error.contains("SYNTHETIC_"));
        assert!(!error.contains("Not found"));
    }

    for options in [
        &["--project", "."][..],
        &["--user-only"][..],
        &["--review"][..],
        &["--packages"][..],
    ] {
        for before in [true, false] {
            let mut command = fixture.command();
            if before {
                command.args(options);
            }
            command
                .args(["inspect", "--allow-redirected-output"])
                .arg(&missing);
            if !before {
                command.args(options);
            }
            let output = command.output().unwrap();
            assert_eq!(output.status.code(), Some(2));
            let error = failure(output);
            assert!(!error.contains("SYNTHETIC_"));
            assert!(!error.contains("Not found"));
        }
    }
    for args in [&["inspect"][..], &["inspect", "missing", "extra"][..]] {
        let output = fixture.command().args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        failure(output);
    }
    let help = report(
        fixture
            .command()
            .args(["inspect", "--help"])
            .output()
            .unwrap(),
    );
    assert!(help.contains("SKILL.md"));
    assert!(help.contains("scripts/"));
    assert!(help.contains("--allow-redirected-output"));
    assert!(help.contains("1  Unavailable or partial inspection"));
}
