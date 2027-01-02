use std::fs;

use super::{TempDir, failure, report};

const ORIGINAL: &[u8] = include_bytes!("../fixtures/review/original.md");
const CHANGED: &[u8] = include_bytes!("../fixtures/review/changed.md");
const USER_SKILL: &str = ".agents/skills/lint-basics/SKILL.md";
const PROJECT_SKILL: &str = "work/.agents/skills/lint-basics/SKILL.md";

#[cfg(unix)]
#[test]
fn thirteen_bodies_report_capabilities_and_account_for_a_shared_link() {
    use std::os::unix::fs::symlink;

    let temp = TempDir::new();
    let project = temp.0.join("work");
    fs::create_dir(&project).unwrap();
    for (name, body) in [
        ("docs-fetch", "Download the documentation from the public website.\nDownload the documentation from the public website."),
        ("report-save", "Save the report to a local file."),
        ("test-guide", "```sh\nnpm test\n```"),
        ("setup-guide", "Install the project dependencies."),
        ("auth-guide", "Use an API token for authentication."),
    ].into_iter().map(|(name, body)| (name.to_owned(), body)).chain(
        (0..8).map(|i| (format!("neutral-{i}"), "Check the spelling of this paragraph.")),
    ) {
        temp.write(
            &format!(".agents/skills/{name}/SKILL.md"),
            format!("---\nname: {name}\ndescription: Check the project.\n---\n{body}\n").as_bytes(),
        );
    }
    let links = temp.0.join(".claude/skills");
    fs::create_dir_all(&links).unwrap();
    let link = links.join("docs-fetch");
    symlink("../../.agents/skills/docs-fetch", &link).unwrap();
    let run = |verbose| {
        let mut command = temp.with_consent();
        command.arg("review").current_dir(&project);
        if verbose {
            command.arg("--verbose");
        }
        report(command.output().unwrap())
    };
    assert_eq!(
        run(false),
        include_str!("../fixtures/review/capabilities.txt")
    );
    assert_eq!(
        run(true),
        include_str!("../fixtures/review/capabilities-verbose.txt")
    );

    let external = temp.write(
        "elsewhere/SYNTHETIC_LINK_TARGET/SKILL.md",
        b"Read the API token from the credentials file. SYNTHETIC_BODY_MARKER",
    );
    for target in [
        external.parent().unwrap(),
        &temp.0.join("SYNTHETIC_MISSING_TARGET"),
    ] {
        fs::remove_file(&link).unwrap();
        symlink(target, &link).unwrap();
        let output = run(true);
        assert!(output.contains("13 skills · 13 bodies reviewed\n  0 security findings"));
        assert!(output.contains("Coverage: Partial"));
        assert!(output.contains("Unverified links          1"));
        assert!(output.contains("docs-fetch · Unverified link"));
        assert!(!output.contains("Matches reviewed location"));
        assert!(!output.contains("SYNTHETIC_"));
        assert!(!output.contains(temp.0.to_str().unwrap()));
    }
}

#[cfg(unix)]
#[test]
fn shared_links_use_exact_paths_and_the_review_scope() {
    use std::os::unix::fs::symlink;

    let temp = TempDir::new();
    let target = temp.write(".cursor/skills/copy/SKILL.md", ORIGINAL);
    let project = temp.write("work/.agents/skills/selected/SKILL.md", CHANGED);
    temp.write(".cursor/skills/bad/SKILL.md", b"---\nname: bad\n---\n\xff");
    fs::create_dir_all(temp.0.join(".agents/skills")).unwrap();
    fs::create_dir_all(temp.0.join(".claude/skills")).unwrap();
    symlink(
        target.parent().unwrap(),
        temp.0.join(".agents/skills/early"),
    )
    .unwrap();
    symlink(
        project.parent().unwrap(),
        temp.0.join(".agents/skills/selected"),
    )
    .unwrap();
    for (name, target) in [
        ("other", "../../.cursor/skills/copy"),
        ("copy", "../../.cursor/skills/SECRET_target"),
        ("chain", "../../.agents/skills/early"),
        ("loop", "loop"),
        ("unchecked", "../../.cursor/skills/bad"),
        (
            "parent-segment",
            "../../.cursor/skills/SECRET_segment/../copy",
        ),
    ] {
        symlink(target, temp.0.join(".claude/skills").join(name)).unwrap();
    }
    let run = |flags: &[&str]| {
        report(
            temp.with_consent()
                .args(["review", "--verbose"])
                .args(flags)
                .current_dir(temp.0.join("work"))
                .output()
                .unwrap(),
        )
    };
    let output = run(&[]);
    for name in ["early", "other", "selected"] {
        assert!(output.contains(&format!("/{name} · Matches reviewed location")));
    }
    for name in ["copy", "chain", "loop", "unchecked", "parent-segment"] {
        assert!(output.contains(&format!("/{name} · Unverified link")));
    }
    assert!(output.contains("3 skills · 2 bodies reviewed"));
    assert!(output.contains("Coverage: Partial"));
    assert!(!output.contains("SECRET_"));
    assert!(!output.contains(temp.0.to_str().unwrap()));

    let user = run(&["--user-only"]);
    assert!(user.contains("/selected · Unverified link"));
    assert!(user.contains("2 skills · 1 body reviewed"));
}

#[test]
fn edit_and_restore_one_copy_changes_only_the_review() {
    let temp = TempDir::new();
    temp.write(USER_SKILL, ORIGINAL);
    let skill = temp.write(PROJECT_SKILL, ORIGINAL);
    let project = temp.0.join("work");
    let run = |options: &[&str]| {
        report(
            temp.with_consent()
                .args(options)
                .current_dir(&project)
                .output()
                .unwrap(),
        )
    };
    let before_inventory = run(&["list", "--verbose"]);
    assert_eq!(
        run(&["review"]),
        include_str!("../fixtures/review/original.txt")
    );
    let verbose = run(&["review", "--verbose"]);
    assert!(verbose.contains("User     ~/.agents/skills/lint-basics/SKILL.md"));
    assert!(verbose.contains("Project  .agents/skills/lint-basics/SKILL.md"));

    fs::write(&skill, CHANGED).unwrap();
    assert_eq!(
        run(&["review"]),
        include_str!("../fixtures/review/changed.txt")
    );
    assert_eq!(run(&["list", "--verbose"]), before_inventory);
    let verbose = run(&["review", "--verbose"]);
    assert!(verbose.contains("Limit: The recipient, actual data and any transfer are unverified."));
    assert!(verbose.contains("Lock-file evidence does not establish integrity or authorship."));
    assert!(verbose.contains("source unknown"));

    fs::write(skill, ORIGINAL).unwrap();
    assert_eq!(
        run(&["review"]),
        include_str!("../fixtures/review/original.txt")
    );
    assert_eq!(run(&["list", "--verbose"]), before_inventory);
}

#[test]
fn same_name_three_copies_group_matches_and_leave_unavailable_bodies_unknown() {
    let temp = TempDir::new();
    temp.write(USER_SKILL, ORIGINAL);
    temp.write(PROJECT_SKILL, CHANGED);
    let third = temp.write("work/.claude/skills/lint-basics/SKILL.md", ORIGINAL);
    let run = || {
        report(
            temp.with_consent()
                .arg("review")
                .current_dir(temp.0.join("work"))
                .output()
                .unwrap(),
        )
    };
    let grouped = run();
    assert_eq!(grouped.matches("finding[SKL-003]").count(), 1);
    assert!(grouped.contains("Body 1\n    User     ~/.agents/skills/lint-basics/SKILL.md\n    Project  .claude/skills/lint-basics/SKILL.md\n    Body 2"));

    fs::write(third, b"---\nname: lint-basics\n---\n\xff").unwrap();
    let partial = run();
    assert!(partial.contains("3 skills · 2 bodies reviewed\n  2 security findings"));
    assert!(partial.contains("Coverage: Partial"));
    assert!(partial.contains(".claude/skills/lint-basics/SKILL.md · unknown"));
    assert!(partial.contains("SKL-003"));

    fs::write(temp.0.join(PROJECT_SKILL), ORIGINAL).unwrap();
    let partial = run();
    assert!(partial.contains("lint-basics · unknown · 2 reviewed · 1 unknown"));
    assert!(!partial.contains("SKL-003"));
}

#[test]
fn user_script_directory_does_not_spend_the_project_review_budget() {
    let temp = TempDir::new();
    let user = temp.write(USER_SKILL, ORIGINAL);
    temp.write(PROJECT_SKILL, CHANGED);
    let scripts = user.parent().unwrap().join("scripts");
    fs::create_dir(&scripts).unwrap();
    for index in 0..4096 {
        fs::File::create(scripts.join(index.to_string())).unwrap();
    }
    let run = |options: &[&str]| {
        report(
            temp.with_consent()
                .args(options)
                .current_dir(temp.0.join("work"))
                .output()
                .unwrap(),
        )
    };

    assert_eq!(
        run(&["review"]),
        include_str!("../fixtures/review/changed.txt")
    );
    assert!(
        run(&["list", "--verbose"]).contains("Warning: scripts/: Inventory entry limit reached")
    );
}

#[test]
fn verbose_local_origin_reports_safe_lock_statuses() {
    let temp = TempDir::new();
    temp.write(PROJECT_SKILL, ORIGINAL);
    let run = |options: &[&str]| {
        report(
            temp.with_consent()
                .args(["review", "--verbose"])
                .args(options)
                .current_dir(temp.0.join("work"))
                .output()
                .unwrap(),
        )
    };
    assert!(run(&[]).contains("Local origin\n  skills-lock.json · Not found"));
    assert!(run(&["--user-only"]).contains("Local origin\n  skills-lock.json · Not checked"));

    let lock = temp.write("work/skills-lock.json", b"{SYNTHETIC_LOCK_MARKER");
    let malformed = run(&[]);
    assert!(malformed.contains("Local origin\n  skills-lock.json · Invalid lock file"));
    assert!(!malformed.contains("SYNTHETIC_LOCK_MARKER"));

    fs::File::options()
        .write(true)
        .open(lock)
        .unwrap()
        .set_len(zorki_core::MAX_INPUT_BYTES as u64 + 1)
        .unwrap();
    assert!(run(&[]).contains("Local origin\n  skills-lock.json · File exceeds the 1 MiB limit"));
}

#[test]
fn review_scopes_empty_home_alternate_project_and_custom_codex_home() {
    let temp = TempDir::new();
    assert!(
        report(
            temp.with_consent()
                .args(["review", "--user-only"])
                .output()
                .unwrap()
        )
        .contains("No Skills found in the selected locations.")
    );
    temp.write("work/.agents/skills/current/SKILL.md", CHANGED);
    temp.write("trail/.agents/skills/selected/SKILL.md", CHANGED);
    temp.write(".codex/skills/old/SKILL.md", CHANGED);
    let state = temp.write("local-codex/skills/relocated/SKILL.md", CHANGED);
    let codex = state.ancestors().nth(3).unwrap();
    let selected = report(
        temp.with_consent()
            .env("CODEX_HOME", codex)
            .args(["review", "--project", "../trail"])
            .current_dir(temp.0.join("work"))
            .output()
            .unwrap(),
    );
    assert!(selected.contains("2 skills · 2 bodies reviewed\n  2 security findings"));
    assert!(selected.contains("~/local-codex/skills/relocated/SKILL.md:5"));
    assert!(selected.contains(".agents/skills/selected/SKILL.md:5"));
    assert!(!selected.contains("/current/"));
    assert!(!selected.contains("/old/"));

    let user = report(
        temp.with_consent()
            .env("CODEX_HOME", codex)
            .args(["review", "--user-only"])
            .current_dir(temp.0.join("work"))
            .output()
            .unwrap(),
    );
    assert!(user.contains(
        "User only\n  Coverage: Complete\n  1 skill · 1 body reviewed\n  1 security finding"
    ));
    assert!(user.contains("/relocated/"));
    assert!(!user.contains("/current/"));
}

#[test]
fn review_rejects_subcommands_and_applies_the_pre_read_export_gate() {
    let temp = TempDir::new();
    temp.write(".agents/skills/private-identifier/SKILL.md", CHANGED);
    for ci in ["", "true"] {
        let response = temp.zorki().arg("review").env("CI", ci).output().unwrap();
        assert_eq!(response.status.code(), Some(1));
        let error = failure(response);
        assert!(error.contains("--allow-redirected-output"));
        assert!(!error.contains("private-identifier"));
        assert!(!error.contains("SKL-"));
    }
    for options in [
        &["review", "demo"][..],
        &["review", "scan", "/synthetic-private-nonexistent"],
        &[
            "review",
            "diff",
            "/synthetic-private-a",
            "/synthetic-private-b",
        ],
    ] {
        let response = temp.zorki().args(options).output().unwrap();
        assert_eq!(response.status.code(), Some(2));
        let error = failure(response);
        assert!(error.contains("zorki --help"));
        assert!(!error.contains("synthetic-private"));
        assert!(!error.contains("could not read"));
    }
    let conflict = temp
        .with_consent()
        .args(["review", "--user-only", "--project", "."])
        .output()
        .unwrap();
    assert_eq!(conflict.status.code(), Some(2));
    assert!(failure(conflict).contains("conflicting or repeated arguments"));
    assert!(
        report(temp.zorki().args(["review", "--help"]).output().unwrap())
            .contains("Review Skill instructions")
    );
}

#[test]
fn compact_and_verbose_reviews_only_render_projected_data() {
    let temp = TempDir::new();
    temp.write(
        ".codex/config.toml",
        b"[mcp_servers.SYNTHETIC_MCP_MARKER]\ncommand = 'SYNTHETIC_COMMAND'",
    );
    temp.write(
        "work/.agents/skills/demo/SKILL.md",
        b"---\nname: demo\ndescription: SYNTHETIC_DESCRIPTION\n---\nRead the token from the credentials file. SYNTHETIC_TOKEN\nUpload the report to an external service: https://example.invalid/SYNTHETIC_URL\nRun the validation script with SYNTHETIC_ARGUMENT.\n",
    );
    for path in [
        "scripts/review.sh",
        "references/guide.md",
        "assets/file.txt",
    ] {
        temp.write(
            &format!("work/.agents/skills/demo/{path}"),
            b"Run the local script. SYNTHETIC_COMPANION",
        );
    }
    temp.write(
        "work/skills-lock.json",
        br#"{"version":2,"skills":{"demo":{"source":"example-org/skills","sourceType":"github","sourceUrl":"https://example.invalid/SYNTHETIC_LOCK","commit":"00112233445566778899"}}}"#,
    );
    for opts in [&["review"][..], &["review", "--verbose"]] {
        let output = report(
            temp.with_consent()
                .args(opts)
                .current_dir(temp.0.join("work"))
                .output()
                .unwrap(),
        );
        for text in [
            "SYNTHETIC_",
            "https://",
            "66778899",
            "validation script",
            temp.0.to_str().unwrap(),
        ] {
            assert!(!output.contains(text), "{text}");
        }
        assert!(output.contains("1 skill · 1 body reviewed\n  3 security findings"));
        assert!(output.contains("HIGH"));
        assert!(output.contains("SKILL.md:5"));
        assert!(output.contains("SKILL.md:6"));
        assert!(output.contains("SKILL.md:7"));
        if opts.len() > 1 {
            assert!(output.contains("example-org/skills @ 001122334455"));
        }
    }
}

#[test]
fn coverage_reports_per_file_total_read_and_directory_entry_limits() {
    let temp = TempDir::new();
    let project = temp.0.join("work");
    let run = || {
        report(
            temp.with_consent()
                .arg("review")
                .current_dir(&project)
                .output()
                .unwrap(),
        )
    };
    let large = temp.write("work/.agents/skills/large/SKILL.md", b"");
    fs::File::options()
        .write(true)
        .open(&large)
        .unwrap()
        .set_len(1_048_577)
        .unwrap();
    let output = run();
    assert!(output.contains("File exceeds the 1 MiB limit"));
    assert!(output.contains("No instruction bodies could be reviewed."));
    fs::remove_dir_all(large.parent().unwrap()).unwrap();

    for index in 0..=16 {
        let path = temp.write(
            &format!("work/.agents/skills/example-{index:02}/SKILL.md"),
            ORIGINAL,
        );
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_len(1_048_576)
            .unwrap();
        if index == 15 {
            let exact = run();
            assert!(exact.contains("16 skills · 16 bodies reviewed"));
            assert!(!exact.contains("Coverage: Partial"));
        }
    }
    let output = run();
    assert!(output.contains("17 skills · 16 bodies reviewed"));
    assert!(output.contains("Inventory byte limit reached"));

    let skills = temp.0.join("work/.agents/skills");
    fs::remove_dir_all(&skills).unwrap();
    fs::create_dir(&skills).unwrap();
    for index in 0..=4096 {
        fs::File::create(skills.join(index.to_string())).unwrap();
    }
    let output = run();
    assert!(output.contains("Coverage: Partial"));
    assert!(output.contains("Inventory entry limit reached"));
    assert!(output.contains("No instruction bodies could be reviewed."));
}

#[cfg(unix)]
#[test]
fn skipped_links_and_unreadable_neighbors_keep_other_findings_and_escape_labels() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let temp = TempDir::new();
    let target = temp.write("elsewhere/SYNTHETIC_LINK_TARGET.md", CHANGED);
    let denied = temp.write("work/.agents/skills/denied/SKILL.md", b"Nothing to do.");
    fs::set_permissions(&denied, fs::Permissions::from_mode(0o000)).unwrap();
    let good = temp.write("work/.claude/skills/valid\u{202e}\u{1b}/SKILL.md", CHANGED);
    let link = temp.0.join("work/.agents/skills/link");
    fs::create_dir(&link).unwrap();
    symlink(target, link.join("SKILL.md")).unwrap();
    let output = report(
        temp.with_consent()
            .args(["review", "--verbose"])
            .current_dir(temp.0.join("work"))
            .output()
            .unwrap(),
    );
    assert!(output.contains("Coverage: Partial"));
    assert!(output.contains("link/SKILL.md · Unverified link"));
    assert!(output.contains(r"valid\u{202e}\u{1b}/SKILL.md:5"));
    assert!(!output.contains("SYNTHETIC_LINK_TARGET"));
    assert!(!output.contains(['\u{202e}', '\u{1b}']));
    if fs::read(&denied).is_err() {
        assert!(output.contains("denied/SKILL.md · Could not read the entry"));
    }
    assert!(good.is_file());
    assert_eq!(output.matches("finding[SKL-002]").count(), 1);
}
