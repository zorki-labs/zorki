use std::fs;

use super::{LOCAL_CODEX, TempDir, failure, report};

fn write_skill(temp: &TempDir, directory: &str, name: &str) {
    temp.write(
        &format!("{directory}/SKILL.md"),
        format!("---\nname: {name}\ndescription: Check the project.\n---\nPRIVATE_BODY_SENTINEL")
            .as_bytes(),
    );
}

#[test]
fn three_project_skills_with_no_mcp_match_the_reference() {
    let temp = TempDir::new();
    macro_rules! copy {
        ($name:literal) => {
            temp.write(
                concat!("project/", $name),
                include_bytes!(concat!("../fixtures/inventory/project/", $name)),
            );
        };
    }
    copy!(".agents/skills/lint-basics/SKILL.md");
    copy!(".agents/skills/lint-basics/scripts/check.sh");
    copy!(".agents/skills/lint-basics/references/guide.md");
    copy!(".claude/skills/release-check/SKILL.md");
    copy!(".cursor/skills/workspace-notes/SKILL.md");
    copy!("skills-lock.json");
    let compact = report(
        temp.list()
            .arg("--cli")
            .current_dir(temp.0.join("project"))
            .output()
            .unwrap(),
    );
    assert_eq!(compact, include_str!("../fixtures/inventory/expected.txt"));
    if !cfg!(feature = "browser") {
        let default = report(
            temp.list()
                .current_dir(temp.0.join("project"))
                .output()
                .unwrap(),
        );
        assert_eq!(compact, default);
    }

    let verbose = report(
        temp.list()
            .arg("--verbose")
            .current_dir(temp.0.join("project"))
            .output()
            .unwrap(),
    );
    assert!(verbose.contains("Path: .agents/skills/lint-basics/SKILL.md"));
    assert!(verbose.contains("Origin: example-org/skills @ 001122334455 (lock file, lint-basics)"));
    assert!(verbose.contains("1 script · references present · assets absent"));
    assert!(verbose.contains("Inspect the build output and record"));
    assert!(!verbose.contains("Synthetic fixture."));
    assert!(
        verbose
            .lines()
            .all(|line| unicode_width::UnicodeWidthStr::width(line) <= 80)
    );
}

#[test]
fn discovery_preserves_distinct_same_named_skills_and_independent_mcp_sources() {
    let temp = TempDir::new();
    write_skill(&temp, ".agents/skills/review", "review");
    write_skill(&temp, "work/.agents/skills/review", "review");
    temp.write(".codex/config.toml", LOCAL_CODEX);
    temp.write(".claude.json", br#"{"projects":{}}"#);
    let output = report(
        temp.list()
            .arg("--verbose")
            .current_dir(temp.0.join("work"))
            .output()
            .unwrap(),
    );
    assert!(output.contains("2 assistant configuration files · 2 skills · 1 MCP server"));
    assert!(output.contains("File found · Section mcpServers absent"));
    assert!(output.contains("Same name: review occurs in 2 locations (2 manifests)"));
    assert!(output.contains("User · ~/.agents/skills/review/SKILL.md"));
    assert!(output.contains("Project · .agents/skills/review/SKILL.md"));
    assert!(output.contains("mcp_servers.shared"));
    assert!(!output.contains("PRIVATE_BODY_SENTINEL"));
}

#[test]
fn same_named_manifests_in_one_directory_count_as_one_location() {
    let temp = TempDir::new();
    write_skill(&temp, "work/.agents/skills/first", "review");
    write_skill(&temp, "work/.agents/skills/second", "review");
    let output = report(
        temp.list()
            .arg("--verbose")
            .current_dir(temp.0.join("work"))
            .output()
            .unwrap(),
    );
    assert!(output.contains("Same name: review occurs in 1 location (2 manifests)"));
    assert!(output.contains(".agents/skills/first/SKILL.md"));
    assert!(output.contains(".agents/skills/second/SKILL.md"));
}

#[test]
fn unicode_lock_evidence_requires_a_valid_object_and_complete_manifest_coverage() {
    let temp = TempDir::new();
    write_skill(&temp, "work/.agents/skills/проверка", "проверка");
    let project = temp.0.join("work");
    let verbose = || {
        report(
            temp.list()
                .arg("--verbose")
                .current_dir(&project)
                .output()
                .unwrap(),
        )
    };
    temp.write(
        "work/skills-lock.json",
        r#"{"version":2,"skills":{"проверка":{"source":"sample/skills","sourceType":"github"}}}"#
            .as_bytes(),
    );
    let complete = verbose();
    assert!(complete.contains("Origin: sample/skills (lock file, проверка)"));
    assert!(!complete.contains("Name invalid"));

    let skipped = temp.write("work/.agents/skills/unknown/SKILL.md", b"");
    fs::File::options()
        .write(true)
        .open(skipped)
        .unwrap()
        .set_len(1_048_577)
        .unwrap();
    let partial = verbose();
    assert!(partial.contains("Origin: origin unverified (lock file)"));
    assert!(partial.contains("проверка · could not verify under partial coverage"));
    assert!(!partial.contains("sample/skills"));

    temp.write(
        "work/skills-lock.json",
        r#"{"version":2,"skills":{"проверка":["synthetic-private/skills","github",null]}}"#
            .as_bytes(),
    );
    let invalid = verbose();
    assert!(invalid.contains("skills-lock.json · Invalid lock file"));
    assert!(!invalid.contains("synthetic-private/skills"));
}

#[test]
#[cfg(unix)]
fn unreadable_and_linked_candidates_leave_readable_siblings_visible() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let temp = TempDir::new();
    write_skill(&temp, "work/.agents/skills/good", "good");
    write_skill(&temp, "work/.agents/skills/denied", "denied");
    write_skill(&temp, ".agents/skills/personal", "personal");
    fs::create_dir(temp.0.join(".cursor")).unwrap();
    symlink(temp.0.join(".agents/skills"), temp.0.join(".cursor/skills")).unwrap();
    let denied = temp.0.join("work/.agents/skills/denied/SKILL.md");
    fs::set_permissions(&denied, fs::Permissions::from_mode(0o000)).unwrap();
    temp.write(
        "work/.claude/skills/broken/SKILL.md",
        b"---\nname: [PRIVATE_PARSER_VALUE\n---\n",
    );
    let too_large = temp.write("work/.claude/skills/large/SKILL.md", b"");
    fs::File::options()
        .write(true)
        .open(too_large)
        .unwrap()
        .set_len(1_048_577)
        .unwrap();
    temp.write(
        "work/.cursor/skills/sensitive/SKILL.md",
        b"---\nname: sensitive\ndescription: 'Authorization: Bearer AUTH_SENTINEL'\n---\nBODY_SENTINEL",
    );
    temp.write(
        "work/skills-lock.json",
        br#"{"version":2,"skills":{"unverified":{"source":"https://user:LOCK_SENTINEL@example.invalid?q=hidden","sourceType":"github"}}}"#,
    );
    let output = report(
        temp.list()
            .arg("--verbose")
            .current_dir(temp.0.join("work"))
            .output()
            .unwrap(),
    );
    assert!(output.contains("Coverage  Partial"));
    assert!(output.contains("~/.cursor/skills · Skipped a link"));
    assert_eq!(
        output
            .matches("Path: ~/.agents/skills/personal/SKILL.md")
            .count(),
        1
    );
    assert!(output.contains("Path: .agents/skills/good/SKILL.md"));
    assert!(output.contains("File exceeds the 1 MiB limit"));
    assert!(output.contains("YAML frontmatter invalid"));
    assert!(output.contains("Description omitted by the privacy filter"));
    assert!(output.contains("unverified · could not verify under partial coverage"));
    if fs::read(denied).is_err() {
        assert!(output.contains("SKILL.md: Could not read the entry"));
    }
    for private in [
        "AUTH_SENTINEL",
        "BODY_SENTINEL",
        "LOCK_SENTINEL",
        "PRIVATE_PARSER_VALUE",
        temp.0.to_str().unwrap(),
    ] {
        assert!(!output.contains(private), "{private}");
    }
}

#[test]
fn alternate_project_and_codex_home_limit_discovery() {
    let temp = TempDir::new();
    write_skill(&temp, ".codex/skills/old-codex", "old-codex");
    write_skill(&temp, "custom/skills/relocated-skill", "relocated-skill");
    write_skill(&temp, "custom/skills/.system", "ignore-system-root");
    write_skill(
        &temp,
        "custom/skills/.system/system-example",
        "system-example",
    );
    write_skill(&temp, "work/.agents/skills/current-skill", "current-skill");
    write_skill(
        &temp,
        "trail/.agents/skills/selected-skill",
        "selected-skill",
    );
    write_skill(
        &temp,
        "neighbor/.agents/skills/neighbor-skill",
        "neighbor-skill",
    );
    let mut command = temp.list();
    command
        .current_dir(temp.0.join("work"))
        .env("CODEX_HOME", temp.0.join("custom"));
    let output = report(
        command
            .args(["--verbose", "--project", "../trail"])
            .output()
            .unwrap(),
    );
    for text in [
        "~/custom/skills/.system/system-example/SKILL.md",
        "relocated-skill",
        "selected-skill",
        "Loading support is unverified",
    ] {
        assert!(output.contains(text), "{text}");
    }
    for text in [
        "current-skill",
        "old-codex",
        "neighbor-skill",
        "ignore-system-root",
    ] {
        assert!(!output.contains(text), "{text}");
    }

    let user = report(
        temp.list()
            .arg("--user-only")
            .current_dir(temp.0.join("work"))
            .output()
            .unwrap(),
    );
    assert!(user.contains("Scope  User only"));
    assert!(user.contains("old-codex"));
    assert!(!user.contains("current-skill"));
    assert!(!user.contains("Project |"));
    let conflict = temp
        .list()
        .args(["--project", "../trail", "--user-only"])
        .output()
        .unwrap();
    assert!(failure(conflict).contains("conflicting or repeated arguments"));
}

#[test]
fn home_as_project_does_not_count_locations_or_read_the_lock_twice() {
    let temp = TempDir::new();
    write_skill(&temp, ".agents/skills/personal", "personal");
    temp.write("skills-lock.json", b"not a project lock");
    let output = report(temp.list().arg("--verbose").output().unwrap());
    assert!(output.contains("The project root is the home directory"));
    assert!(output.contains("0 assistant configuration files · 1 skill · 0 MCP servers"));
    assert!(!output.contains("Project |"));
    assert!(!output.contains("skills-lock.json"));
}

#[test]
fn private_inventory_modes_keep_redirected_output_guarded() {
    let temp = TempDir::new();
    write_skill(&temp, ".agents/skills/private-name", "private-name");
    for options in [
        vec!["--verbose"],
        vec!["--user-only"],
        vec!["--project", "."],
    ] {
        let response = temp
            .zorki()
            .arg("list")
            .args(options)
            .env("CI", "true")
            .output()
            .unwrap();
        let error = failure(response);
        assert!(error.contains("--allow-redirected-output"));
        assert!(!error.contains("private-name"));
    }
    let failure = failure(temp.zorki().args(["--verbose", "demo"]).output().unwrap());
    assert!(failure.contains("unexpected argument"));
}

#[test]
fn manifest_reads_accept_an_exact_budget_and_report_real_exhaustion() {
    let temp = TempDir::new();
    let write_manifest = |index| {
        let folder = format!("work/.agents/skills/sample-{index:02}");
        write_skill(&temp, &folder, &format!("sample-{index:02}"));
        let path = temp.0.join(folder).join("SKILL.md");
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_len(1_048_576)
            .unwrap();
    };
    for index in 0..16 {
        write_manifest(index);
    }
    let verbose = || {
        report(
            temp.list()
                .arg("--verbose")
                .current_dir(temp.0.join("work"))
                .output()
                .unwrap(),
        )
    };
    let exact = verbose();
    assert!(exact.contains("16 skills"));
    assert!(exact.contains("Path: .agents/skills/sample-15/SKILL.md"));
    assert!(!exact.contains("Inventory byte limit reached"));
    assert!(!exact.contains("Coverage  Partial"));

    write_manifest(16);
    let output = verbose();
    assert!(output.contains("17 skills"));
    assert!(output.contains("Inventory byte limit reached"));
    assert!(output.contains("Coverage  Partial"));
}
