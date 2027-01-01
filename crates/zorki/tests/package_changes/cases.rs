use std::fs;
use std::os::unix::fs::symlink;
use std::process::Output;

use super::{failure, report, support::Environment};

const SKILL: &str = "work/.agents/skills/report-format";
const MANIFEST: &[u8] = include_bytes!("../fixtures/packages/report-format.md");
const NEUTRAL: &[u8] = include_bytes!("../fixtures/packages/neutral.txt");
const NETWORK: &[u8] = include_bytes!("../fixtures/packages/network.txt");

fn partial(output: Output) -> String {
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("Coverage: Partial"), "{text}");
    text
}

#[test]
fn script_only_change_preserves_baseline_through_repeated_comparisons() {
    let f = Environment::new("work");
    let manifest = f.manifest(SKILL, MANIFEST);
    let script = f.script(SKILL, "format.py", NEUTRAL);
    report(f.run(&["snapshot", "--packages"]));
    let baseline = f.baseline();
    let saved = fs::read(&baseline).unwrap();
    let before = report(f.run(&["changes", "--packages"]));
    assert!(before.contains("No changes in the supported evidence."));
    fs::write(&script, NETWORK).unwrap();
    let changes = report(f.run(&["changes", "--packages"]));
    for text in [
        "1 modified",
        "SKILL.md body · Unchanged",
        "scripts/format.py · Modified",
        "+ CAP-001 Network access",
        "scripts/format.py:2",
        "No matching direct instruction detected",
        "Coverage: Complete",
        "Package scope: SKILL.md and direct scripts/ entries",
    ] {
        assert!(changes.contains(text), "{text}: {changes}");
    }
    let verbose = report(f.run(&["changes", "--packages", "-v"]));
    assert!(verbose.contains("Schema 4"));
    assert!(verbose.contains("Script analyzer"));
    assert!(verbose.contains("not observed → observed"));
    assert_eq!(changes, report(f.run(&["changes", "--packages"])));
    assert_eq!(fs::read(&baseline).unwrap(), saved);
    assert_eq!(fs::read(manifest).unwrap(), MANIFEST);
    fs::write(&script, NEUTRAL).unwrap();
    assert_eq!(report(f.run(&["changes", "--packages"])), before);
    fs::write(&script, NETWORK).unwrap();
    report(f.run(&["snapshot", "--packages", "--replace"]));
    assert_ne!(fs::read(&baseline).unwrap(), saved);
    assert_eq!(report(f.run(&["changes", "--packages"])), before);
    fs::write(script, [0u8]).unwrap();
    report(f.run(&["snapshot", "--packages", "--delete"]));
    assert!(!baseline.exists());
}

#[test]
fn profiles_are_independent_across_scopes_and_damaged_state() {
    let f = Environment::new("work");
    f.manifest(SKILL, MANIFEST);
    let absent = f.run(&["changes", "--packages"]);
    assert!(failure(absent).contains("zorki snapshot --packages"));
    assert!(!f.state.exists());
    report(f.run(&["snapshot"]));
    let ordinary_path = f.baseline();
    let original = fs::read(&ordinary_path).unwrap();
    assert!(failure(f.run(&["changes", "--packages"])).contains("zorki snapshot --packages"));
    assert!(
        failure(f.run(&["snapshot", "--packages", "--replace"]))
            .contains("zorki snapshot --packages")
    );

    report(f.run(&["snapshot", "--packages", "--project", "."]));
    let package_path = f
        .baselines()
        .into_iter()
        .find(|path| path != &ordinary_path)
        .unwrap();
    let package = fs::read_to_string(&package_path).unwrap();
    assert!(failure(f.run(&["snapshot", "--packages"])).contains("snapshot --packages --replace"));
    report(f.run(&["snapshot", "--packages", "--user-only"]));
    assert_eq!(f.baselines().len(), 3);
    assert!(report(f.run(&["changes", "--packages", "--user-only"])).contains("User only"));
    for broken in [
        "{PRIVATE_INVALID_DATA".into(),
        package.replace("\"schema\":4", "\"schema\":99"),
    ] {
        fs::write(&package_path, &broken).unwrap();
        let error = failure(f.run(&["changes", "--packages"]));
        assert!(error.contains("baseline"));
        assert!(!error.contains("PRIVATE_"));
        assert!(failure(f.run(&["snapshot", "--packages", "--replace"])).contains("baseline"));
        assert_eq!(fs::read_to_string(&package_path).unwrap(), broken);
        assert!(report(f.run(&["changes"])).contains("No changes"));
    }
    report(f.run(&["snapshot", "--packages", "--delete"]));
    assert_eq!(fs::read(&ordinary_path).unwrap(), original);
    assert_eq!(f.baselines().len(), 2);
}

#[test]
fn removing_the_manifest_leaves_previously_tracked_scripts_unknown() {
    let f = Environment::new("work");
    let manifest = f.manifest(SKILL, MANIFEST);
    let script = f.script(SKILL, "format.py", NETWORK);
    report(f.run(&["snapshot", "--packages"]));
    let baseline = f.baseline();
    let saved = fs::read(&baseline).unwrap();

    fs::remove_file(&manifest).unwrap();
    let changes = partial(f.run(&["changes", "--packages"]));
    assert!(changes.contains("Skills · 0 added · 0 modified · 1 removed · 0 unknown"));
    assert!(changes.contains("Scripts · 0 added · 0 modified · 0 removed · 1 unknown"));
    assert!(changes.contains("Package manifest unavailable"));
    assert!(changes.contains("scripts/format.py · Unknown"));
    assert!(changes.contains("? CAP-001 Network access · Code"));
    assert!(!changes.contains("− CAP-001"));
    assert_eq!(fs::read(&script).unwrap(), NETWORK);

    fs::write(manifest, MANIFEST).unwrap();
    fs::remove_file(script).unwrap();
    let changes = report(f.run(&["changes", "--packages"]));
    assert!(changes.contains("Coverage: Complete"));
    assert!(changes.contains("scripts/format.py · Removed"));
    assert!(changes.contains("− CAP-001 Network access · Code"));
    assert_eq!(fs::read(baseline).unwrap(), saved);
}

#[test]
fn unavailable_script_name_is_distinct_from_a_literal_filename() {
    let f = Environment::new("work");
    f.manifest(SKILL, MANIFEST);
    report(f.run(&["snapshot", "--packages"]));
    let baseline = f.baseline();
    let saved = fs::read(&baseline).unwrap();
    let unnamed = f.script(SKILL, "SYNTHETIC_WITHHELD:script.py", NEUTRAL);
    rustix::fs::mkfifoat(
        rustix::fs::CWD,
        unnamed.parent().unwrap().join("(unavailable name)"),
        rustix::fs::Mode::RUSR,
    )
    .unwrap();

    let snapshot = partial(f.run(&["snapshot", "--packages", "--replace"]));
    let changes = partial(f.run(&["changes", "--packages"]));
    for output in [snapshot, changes] {
        let output = output.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(
            output
                .matches("/scripts · Some script entry names are unavailable")
                .count(),
            1,
            "{output}"
        );
        assert_eq!(
            output
                .matches("/scripts · Skipped a script entry whose name is unavailable")
                .count(),
            1,
            "{output}"
        );
        assert_eq!(
            output
                .matches("/scripts/(unavailable name) · Skipped an unsafe")
                .count(),
            1,
            "{output}"
        );
        assert!(!output.contains("SYNTHETIC_WITHHELD"));
    }

    let review = report(f.run(&["review", "--packages"]));
    let inspection = partial(f.run(&["inspect", ".agents/skills/report-format"]));
    for output in [review, inspection] {
        assert!(output.contains("scripts/ · Skipped a script entry whose name is unavailable"));
        assert_eq!(
            output
                .matches("scripts/(unavailable name) · Skipped an unsafe")
                .count(),
            1
        );
        assert!(!output.contains("SYNTHETIC_WITHHELD"));
    }
    assert_eq!(fs::read(baseline).unwrap(), saved);
}

#[test]
fn newly_seen_oversized_script_counts_as_unknown() {
    let f = Environment::new("work");
    f.manifest(SKILL, MANIFEST);
    report(f.run(&["snapshot", "--packages"]));
    let script = f.script(SKILL, "new.py", b"");
    fs::File::options()
        .write(true)
        .open(script)
        .unwrap()
        .set_len(zorki_core::MAX_INPUT_BYTES as u64 + 1)
        .unwrap();

    let changed = partial(f.run(&["changes", "--packages"]));
    assert!(
        changed.contains("Scripts · 0 added · 0 modified · 0 removed · 1 unknown"),
        "{changed}"
    );
    assert!(changed.contains("scripts/new.py · Unknown"));
    let words = changed.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(words.contains("File exceeds the 1 MiB limit"));
}

#[test]
fn unknown_scripts_keep_positive_changes_and_block_snapshot_publication() {
    let f = Environment::new("work");
    f.manifest(SKILL, MANIFEST);
    let a = f.script(SKILL, "a.py", NEUTRAL);
    let b = f.script(SKILL, "b.py", NETWORK);
    let c = f.script(SKILL, "c.py", NEUTRAL);
    fs::remove_file(&b).unwrap();
    symlink("PRIVATE_TARGET", &b).unwrap();
    partial(f.run(&["snapshot", "--packages"]));
    assert!(!f.state.exists());
    fs::remove_file(&b).unwrap();
    fs::write(&b, NETWORK).unwrap();
    report(f.run(&["snapshot", "--packages"]));
    let path = f.baseline();
    let saved = fs::read(&path).unwrap();

    fs::remove_file(&b).unwrap();
    symlink("PRIVATE_TARGET", &b).unwrap();
    fs::File::options()
        .write(true)
        .open(c)
        .unwrap()
        .set_len(1_048_577)
        .unwrap();
    fs::write(&a, b"open('PRIVATE_OUTPUT', 'w')\n").unwrap();
    let changes = partial(f.run(&["changes", "--packages"]));
    for present in [
        "a.py · Modified",
        "b.py · Unknown",
        "c.py · Unknown",
        "+ CAP-003",
        "Skipped a link",
        "1 MiB",
    ] {
        assert!(changes.contains(present), "{present}: {changes}");
    }
    assert!(!changes.contains("− CAP-001"));
    assert!(!changes.contains("PRIVATE_"));
    partial(f.run(&["snapshot", "--packages", "--replace"]));
    assert_eq!(fs::read(&path).unwrap(), saved);
}

#[test]
fn unread_code_limits_the_comparison_without_failing_it() {
    let f = Environment::new("work");
    f.manifest(SKILL, MANIFEST);
    f.script(SKILL, "format.py", NEUTRAL);
    let unread = f.script(
        SKILL,
        "run.js",
        b"fetch('https://example.invalid/PRIVATE')\n",
    );
    report(f.run(&["snapshot", "--packages"]));
    let changes = report(f.run(&["changes", "--packages"]));
    assert!(changes.contains("Coverage: Limited"), "{changes}");
    assert!(!changes.contains("Coverage: Complete"));
    assert!(changes.contains("review --packages"));
    assert!(!changes.contains("PRIVATE"));
    fs::rename(&unread, unread.with_extension("txt")).unwrap();
    // The baseline still describes a package with unread code.
    let changes = report(f.run(&["changes", "--packages"]));
    assert!(changes.contains("Coverage: Limited"), "{changes}");
    assert!(!changes.contains("review --packages"));
    report(f.run(&["snapshot", "--packages", "--replace"]));
    let changes = report(f.run(&["changes", "--packages"]));
    assert!(changes.contains("Coverage: Complete"), "{changes}");
}

#[test]
fn moving_an_operation_out_of_unread_code_does_not_make_it_new() {
    let f = Environment::new("work");
    f.manifest(SKILL, MANIFEST);
    let unread = f.script(SKILL, "run.js", b"fetch('PRIVATE_URL')\n");
    report(f.run(&["snapshot", "--packages"]));
    let saved = fs::read_to_string(f.baseline()).unwrap();
    assert!(!saved.contains("run.js") && !saved.contains("PRIVATE_"));
    fs::remove_file(unread).unwrap();
    f.script(SKILL, "run.py", NETWORK);
    let changes = report(f.run(&["changes", "--packages"]));
    for text in [
        "Coverage: Limited",
        "The baseline contains possible code that was not analyzed.",
        "scripts/run.py · Added",
        "? CAP-001 Network access · Code",
        "Code · scripts/run.py:2",
    ] {
        assert!(changes.contains(text), "{text}: {changes}");
    }
    assert!(!changes.contains("+ CAP-001 Network access"));
    assert!(!changes.contains("review --packages"));

    report(f.run(&["snapshot", "--packages", "--replace"]));
    let settled = report(f.run(&["changes", "--packages"]));
    assert!(settled.contains("Coverage: Complete"));
}

#[test]
fn consent_locking_and_privacy_apply_to_package_state() {
    use rustix::fs::{FlockOperation, flock};

    let f = Environment::new("work");
    f.manifest(SKILL, b"---\nname: report-format\ndescription: PRIVATE_DESCRIPTION\n---\nUpload the report to an external service. PRIVATE_BODY\n");
    let script = f.script(SKILL, "report.py", b"# PRIVATE_SCRIPT\nprint('summary')\n");
    f.script(SKILL, "PRIVATE_UNSUPPORTED.txt", b"PRIVATE_CONTENT");
    for args in [
        &["snapshot", "--packages"][..],
        &["changes", "--packages"],
        &["snapshot", "--packages", "--delete"],
    ] {
        for ci in ["", "true"] {
            let result = f.command().env("CI", ci).args(args).output().unwrap();
            assert!(failure(result).contains("--allow-redirected-output"));
        }
    }
    assert!(!f.state.exists());
    let output = f.run(&["snapshot", "--packages", "--replace", "--delete"]);
    assert_eq!(output.status.code(), Some(2));
    report(f.run(&["snapshot", "--packages"]));
    let baseline = f.baseline();
    let saved = fs::read_to_string(&baseline).unwrap();
    assert!(saved.contains("scripts/report.py"));
    assert!(saved.contains("CAP-001"));
    assert!(saved.contains("SKL-002"));
    for hidden in ["PRIVATE_", f.temp.0.to_str().unwrap(), "first_line"] {
        assert!(!saved.contains(hidden));
    }
    let state = fs::File::open(&f.state).unwrap();
    flock(&state, FlockOperation::NonBlockingLockExclusive).unwrap();
    assert!(failure(f.run(&["snapshot", "--packages", "--replace"])).contains("Another process"));
    fs::write(script, NETWORK).unwrap();
    let changed = report(f.run(&["changes", "--packages", "-v"]));
    assert!(!changed.contains("PRIVATE_"));
    assert!(!changed.contains(f.temp.0.to_str().unwrap()));
    assert!(!changed.contains("https://"));
    assert_eq!(fs::read_to_string(baseline).unwrap(), saved);
}

#[test]
fn a_possibly_reassigned_name_leaves_the_capability_change_unknown() {
    let f = Environment::new("work");
    f.manifest(SKILL, MANIFEST);
    let script = f.script(SKILL, "format.py", NETWORK);
    report(f.run(&["snapshot", "--packages"]));
    fs::write(
        script,
        b"from urllib.request import urlopen\nif flag:\n    urlopen = helper\nurlopen('SYNTHETIC_URL')\n",
    )
    .unwrap();
    let changes = report(f.run(&["changes", "--packages"]));
    for text in [
        "0 new · 0 no longer observed · 1 unknown",
        "? CAP-001 · Code in this file · ambiguous at line 4",
        "? CAP-001 Network access · Code",
        "Candidate · scripts/format.py:4",
        "A tracked name may have been reassigned before this call.",
        "Coverage: Complete",
    ] {
        assert!(changes.contains(text), "{text}: {changes}");
    }
    assert!(!changes.contains("SYNTHETIC_"));
    let verbose = report(f.run(&["changes", "--packages", "--verbose"]));
    assert!(verbose.contains("Code · current evidence is ambiguous"));

    let review = report(f.run(&["review", "--packages"]));
    for text in [
        "0 code capabilities to review",
        "1 ambiguous candidate",
        "Candidate     scripts/format.py:4",
    ] {
        assert!(review.contains(text), "{text}: {review}");
    }
    assert!(!review.contains("No supported operations recognized"));
}
