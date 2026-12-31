use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::Stdio;

use super::support::Environment;
use super::{example, failure, report};

const ORIGINAL: &[u8] = include_bytes!("../fixtures/review/original.md");
const CHANGED: &[u8] = include_bytes!("../fixtures/review/changed.md");
const USER: &str = "home/.agents/skills/lint-basics/SKILL.md";
const PROJECT: &str = "project/.agents/skills/lint-basics/SKILL.md";

#[test]
fn snapshot_and_changes_use_the_product_state_directory_by_default() {
    let f = Environment::new("project");
    f.write(PROJECT, ORIGINAL);
    let state = f.home.join(if cfg!(target_os = "macos") {
        "Library/Application Support/Zorki"
    } else {
        ".local/state/zorki"
    });
    let run = |operation: &str| {
        f.command()
            .env_remove("ZORKI_STATE_DIR")
            .env_remove("XDG_STATE_HOME")
            .args([operation, "--allow-redirected-output"])
            .output()
            .unwrap()
    };
    assert!(failure(run("changes")).contains("No baseline for this scope"));
    assert!(!state.exists());
    report(run("snapshot"));
    assert!(state.is_dir());
    assert!(!f.state.exists());
    assert!(report(run("changes")).contains("No changes in the supported evidence."));
}

#[test]
fn two_copies_can_be_edited_and_restored_across_processes_without_replacing_the_baseline() {
    let f = Environment::new("project");
    f.write(USER, ORIGINAL);
    let skill = f.write(PROJECT, ORIGINAL);
    let missing = failure(f.run(&["changes"]));
    assert!(missing.contains("No baseline for this scope"));
    assert!(!f.state.exists());

    let saved = report(f.run(&["snapshot"]));
    assert!(saved.contains("2 Skill bodies reviewed"));
    let baseline = f.baseline();
    let original = fs::read(&baseline).unwrap();
    let unchanged = report(f.run(&["changes", "--project", "."]));
    assert!(unchanged.contains("2 bodies reviewed"));
    assert!(unchanged.contains("0 added · 0 modified · 0 removed · 0 unknown"));
    assert!(unchanged.contains("0 new findings · 0 no longer observed"));
    assert!(failure(f.run(&["snapshot"])).contains("--replace"));

    fs::write(&skill, CHANGED).unwrap();
    let changed = report(f.run(&["changes"]));
    assert_eq!(changed, include_str!("../fixtures/snapshot/changed.txt"));
    assert_eq!(changed, report(f.run(&["changes"])));
    assert_eq!(fs::read(&baseline).unwrap(), original);

    fs::write(&skill, ORIGINAL).unwrap();
    assert_eq!(report(f.run(&["changes"])), unchanged);
    assert_eq!(fs::read(&baseline).unwrap(), original);

    fs::write(&skill, CHANGED).unwrap();
    report(f.run(&["snapshot", "--replace"]));
    assert_ne!(fs::read(&baseline).unwrap(), original);
    fs::write(skill, ORIGINAL).unwrap();
    let restored = report(f.run(&["changes"]));
    assert!(restored.contains("0 new findings · 2 no longer observed"));
    assert!(restored.contains("NO LONGER OBSERVED  SKL-002"));
    assert!(restored.contains("NO LONGER OBSERVED  SKL-003"));
}

#[test]
fn body_normalization_and_finding_identity_ignore_headers_crlf_and_line_moves() {
    let f = Environment::new("project");
    let skill = f.write(PROJECT, ORIGINAL);
    report(f.run(&["snapshot"]));
    let as_crlf = String::from_utf8_lossy(ORIGINAL)
        .replace("Check formatting.", "Different description.")
        .replace('\n', "\r\n");
    fs::write(&skill, as_crlf).unwrap();
    assert!(report(f.run(&["changes"])).contains("0 modified"));

    fs::write(&skill, ORIGINAL.strip_suffix(b"\n").unwrap()).unwrap();
    let neutral = report(f.run(&["changes"]));
    assert!(neutral.contains("1 modified"));
    assert!(neutral.contains("Instruction body changed"));
    assert!(neutral.contains("0 new findings"));

    fs::write(&skill, CHANGED).unwrap();
    report(f.run(&["snapshot", "--replace"]));
    let moved = String::from_utf8_lossy(CHANGED).replace("Upload", "\n\nUpload");
    fs::write(skill, moved).unwrap();
    let current = report(f.run(&["changes"]));
    assert!(current.contains("1 modified"));
    assert!(current.contains("0 new findings · 0 no longer observed"));
}

#[test]
fn moved_skill_is_removed_and_added_and_origin_changes_are_grouped() {
    let f = Environment::new("project");
    let skill = f.write(PROJECT, ORIGINAL);
    let lock = f.write("project/skills-lock.json", br#"{"version":2,"skills":{"lint-basics":{"source":"demo/skills","sourceType":"github","commit":"0011223344556677"}}}"#);
    report(f.run(&["snapshot"]));

    fs::write(&lock, br#"{"version":2,"skills":{"lint-basics":{"source":"another/skills","sourceType":"github","commit":"1111223344556677"}}}"#).unwrap();
    fs::write(
        &skill,
        String::from_utf8_lossy(ORIGINAL).replace("name: lint-basics", "name: example"),
    )
    .unwrap();
    let changed = report(f.run(&["changes", "--verbose"]));
    assert!(changed.contains("1 modified"));
    assert!(changed.contains("Declared name changed"));
    assert!(changed.contains("Local origin evidence changed"));
    assert!(changed.contains("demo/skills @ 001122334455"));
    assert!(changed.contains("another/skills @ 111122334455"));

    fs::rename(
        skill.parent().unwrap(),
        f.project.join(".agents/skills/relocated"),
    )
    .unwrap();
    let moved = report(f.run(&["changes"]));
    assert!(moved.contains("1 added · 0 modified · 1 removed"));
}

#[test]
fn mcp_changes_reuse_tool_membership_and_distinguish_absent_and_empty_filters() {
    let f = Environment::new("project");
    let config = fs::read(example("before.toml")).unwrap();
    fs::write(f.codex.join("config.toml"), config).unwrap();
    report(f.run(&["snapshot"]));
    let after = fs::read(example("after.toml")).unwrap();
    fs::write(f.codex.join("config.toml"), after).unwrap();
    let output = report(f.run(&["changes", "--verbose"]));
    assert!(output.contains("0 added · 1 modified · 0 removed"));
    assert!(output.contains("MODIFIED  MCP    tracker"));
    assert!(output.contains("Tool issues.update · no explicit rule → allow-listed"));
    assert!(!output.contains("MCP    docs"));
    assert!(output.contains("Codex MCP · present → present"));

    let present = b"[mcp_servers.tracker]\ncommand = 'SYNTHETIC_IGNORED'\n";
    fs::write(f.codex.join("config.toml"), present).unwrap();
    report(f.run(&["snapshot", "--replace"]));
    fs::write(
        f.codex.join("config.toml"),
        [
            present.as_slice(),
            b"enabled_tools = []\ndisabled_tools = []\n",
        ]
        .concat(),
    )
    .unwrap();
    let lists = report(f.run(&["changes", "--verbose"]));
    assert!(lists.contains("1 modified"));
    assert!(lists.contains("Allow-list presence changed"));
    assert!(lists.contains("Deny-list presence changed"));
    assert!(lists.contains("Allow list absent · deny list absent"));
    assert!(lists.contains("Allow list present · deny list present"));
}

#[test]
fn project_scopes_user_only_and_overridden_roots_cannot_share_baselines() {
    let f = Environment::new("project");
    let first = f.temp.0.join("first/same");
    let second = f.temp.0.join("second/same");
    for path in [&first, &second] {
        fs::create_dir_all(path).unwrap();
        report(f.run(&["snapshot", "--project", path.to_str().unwrap()]));
    }
    report(f.run(&["snapshot", "--user-only"]));
    let paths = f.baselines();
    assert_eq!(paths.len(), 3);
    report(f.run(&["snapshot", "--delete", "--project", first.to_str().unwrap()]));
    let survivor = report(f.run(&["changes", "--project", second.to_str().unwrap()]));
    assert!(survivor.contains("User + Project"));
    assert!(report(f.run(&["changes", "--user-only"])).contains("User only"));
    assert!(
        failure(f.run(&["changes", "--project", first.to_str().unwrap()])).contains("No baseline")
    );
    assert_eq!(f.baselines().len(), 2);

    let other = f.temp.0.join("other-codex");
    fs::create_dir(&other).unwrap();
    let missing = failure(
        f.command()
            .env("CODEX_HOME", other)
            .args(["changes", "--user-only", "--allow-redirected-output"])
            .output()
            .unwrap(),
    );
    assert!(missing.contains("No baseline"));
}

#[test]
fn baseline_addresses_derive_from_the_selected_scope_parts() {
    use zorki_core::environment::ScopeKey;

    let f = Environment::new("project");
    let default_codex = f.home.join(".codex");
    let another_root = f.temp.0.join("synthetic-claude");
    for path in [&default_codex, &another_root] {
        fs::create_dir(path).unwrap();
    }
    for (custom_codex, user_only) in [(false, false), (true, false), (true, true)] {
        let (codex_tag, codex_path): (&[u8], _) = if custom_codex {
            (b"override", &f.codex)
        } else {
            (b"default", &default_codex)
        };
        let parts: [&[u8]; 6] = [
            if user_only { b"user" } else { b"project" },
            f.home.as_os_str().as_encoded_bytes(),
            codex_tag,
            codex_path.as_os_str().as_encoded_bytes(),
            if user_only {
                b""
            } else {
                f.project.as_os_str().as_encoded_bytes()
            },
            b"packages",
        ];
        for packages in [false, true] {
            let options = if user_only { Some("--user-only") } else { None };
            let profile = if packages { Some("--packages") } else { None };
            let mut command = f.command();
            if !custom_codex {
                command.env_remove("CODEX_HOME");
            }
            report(
                command
                    .env("CLAUDE_CONFIG_DIR", &another_root)
                    .arg("snapshot")
                    .args(options)
                    .args(profile)
                    .arg("--allow-redirected-output")
                    .output()
                    .unwrap(),
            );
            let expected = ScopeKey::derive(&parts[..5 + usize::from(packages)]);
            assert!(f.state.join(expected.filename()).is_file());
        }
    }
}

#[test]
fn an_unavailable_override_does_not_confirm_removals() {
    let f = Environment::new("project");
    f.write("codex/skills/.system/lint-basics/SKILL.md", ORIGINAL);
    f.write(
        "codex/config.toml",
        b"[mcp_servers.synthetic]\ncommand = 'SYNTHETIC_IGNORED'\n",
    );
    report(f.run(&["snapshot", "--user-only"]));

    fs::remove_dir_all(&f.codex).unwrap();
    let partial = f.run(&["changes", "--user-only", "--verbose"]);
    assert_eq!(partial.status.code(), Some(1));
    let text = String::from_utf8(partial.stdout).unwrap();
    assert!(text.contains("Coverage: Partial"));
    assert!(text.contains("UNKNOWN   Skill  lint-basics"), "{text}");
    assert!(text.contains("Codex MCP · present → unknown"));
    assert!(!text.contains(f.codex.to_str().unwrap()));

    fs::create_dir(&f.codex).unwrap();
    let covered = report(f.run(&["changes", "--user-only", "--verbose"]));
    assert!(
        covered.contains("REMOVED   Skill  lint-basics"),
        "{covered}"
    );
    assert!(covered.contains("Codex MCP · present → absent"));
}

#[test]
fn only_covered_locations_confirm_removals_or_findings_no_longer_observed() {
    let f = Environment::new("project");
    let project_skill = f.write(PROJECT, CHANGED);
    let user_skill = f.write(USER, ORIGINAL);
    report(f.run(&["snapshot"]));
    let baseline = fs::read(f.baseline()).unwrap();
    let skill_dir = project_skill.parent().unwrap();
    fs::remove_dir_all(skill_dir).unwrap();
    assert_eq!(
        fs::read_dir(skill_dir.parent().unwrap()).unwrap().count(),
        0
    );
    let removed = report(f.run(&["changes"]));
    assert!(removed.contains("0 added · 0 modified · 1 removed · 0 unknown"));
    assert!(removed.contains("0 new findings · 2 no longer observed"));

    let elsewhere = f.write("elsewhere/SYNTHETIC_TARGET", ORIGINAL);
    fs::create_dir(skill_dir).unwrap();
    symlink(elsewhere, project_skill).unwrap();
    fs::write(
        user_skill,
        b"---\nname: lint-basics\n---\nCheck documentation locally.\n",
    )
    .unwrap();
    let partial = f.run(&["changes"]);
    assert_eq!(partial.status.code(), Some(1));
    let text = String::from_utf8(partial.stdout).unwrap();
    assert!(text.contains("0 added · 1 modified · 0 removed · 1 unknown"));
    assert!(text.contains("Coverage: Partial"));
    assert!(text.contains("0 new findings · 0 no longer observed"));
    assert!(!text.contains("No changes"));
    assert!(!text.contains("SYNTHETIC_TARGET"));

    let moved = f.temp.0.join("moved");
    fs::rename(&f.project, &moved).unwrap();
    let partial = f
        .command()
        .current_dir(&f.home)
        .args([
            "changes",
            "--project",
            f.project.to_str().unwrap(),
            "--allow-redirected-output",
        ])
        .output()
        .unwrap();
    assert_eq!(partial.status.code(), Some(1));
    let text = String::from_utf8(partial.stdout).unwrap();
    assert!(text.contains("Project root"));
    assert!(text.contains("0 removed · 1 unknown"));
    assert_eq!(fs::read(f.baseline()).unwrap(), baseline);

    let deleted = f
        .command()
        .current_dir(&f.home)
        .args([
            "snapshot",
            "--delete",
            "--project",
            f.project.to_str().unwrap(),
            "--allow-redirected-output",
        ])
        .output()
        .unwrap();
    report(deleted);
    assert!(moved.exists());
}

#[test]
fn shared_user_link_allows_capture_without_becoming_a_second_skill() {
    let f = Environment::new("project");
    f.write(USER, ORIGINAL);
    let link = f.home.join(".claude/skills/lint-basics");
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    symlink("../../.agents/skills/lint-basics", &link).unwrap();

    assert!(report(f.run(&["review"])).contains("1 matches an already reviewed location"));
    assert!(report(f.run(&["snapshot"])).contains("1 Skill bodies reviewed"));
    let baseline = f.baseline();
    let bytes = fs::read(&baseline).unwrap();
    let state = std::str::from_utf8(&bytes).unwrap();
    assert_eq!(
        state
            .matches("\"relative_path\":\"lint-basics/SKILL.md\"")
            .count(),
        1
    );
    assert!(!state.contains("../../.agents/skills/"));
    assert!(report(f.run(&["changes"])).contains("No changes in the supported evidence."));

    fs::remove_file(&link).unwrap();
    symlink("SYNTHETIC_UNAVAILABLE_TARGET", link).unwrap();
    let unresolved = f.run(&["changes"]);
    assert_eq!(unresolved.status.code(), Some(1));
    let text = String::from_utf8(unresolved.stdout).unwrap();
    assert!(text.contains("Coverage: Partial"));
    assert!(!text.contains("SYNTHETIC_UNAVAILABLE_TARGET"));
    assert_eq!(fs::read(baseline).unwrap(), bytes);
}

#[test]
fn nested_codex_skill_can_confirm_a_shared_link() {
    let f = Environment::new("project");
    let target = f.write("codex/skills/.system/lint-basics/SKILL.md", ORIGINAL);
    let link = f.home.join(".cursor/skills/lint-basics");
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    symlink(target.parent().unwrap(), &link).unwrap();

    let review = report(f.run(&["review", "--user-only"]));
    assert!(review.contains("1 matches an already reviewed location"));
    assert!(review.contains("1 body reviewed"));
    assert!(!review.contains(f.codex.to_str().unwrap()));
}

#[test]
fn shared_link_at_an_old_manifest_directory_leaves_identity_unknown() {
    let f = Environment::new("project");
    f.write(USER, ORIGINAL);
    let copy = f.write("home/.claude/skills/lint-basics/SKILL.md", CHANGED);
    report(f.run(&["snapshot"]));
    let baseline = f.baseline();
    let bytes = fs::read(&baseline).unwrap();

    let directory = copy.parent().unwrap();
    fs::remove_dir_all(directory).unwrap();
    symlink("../../.agents/skills/lint-basics", directory).unwrap();
    let changes = f.run(&["changes"]);
    assert_eq!(changes.status.code(), Some(1));
    let text = String::from_utf8(changes.stdout).unwrap();
    assert!(text.contains("0 removed · 1 unknown"));
    let diagnostic = text.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(diagnostic.contains("Shared link obscures a previously observed Skill"));
    assert!(!text.contains("NO LONGER OBSERVED"));
    assert_eq!(fs::read(baseline).unwrap(), bytes);
}

#[test]
fn accounted_project_link_does_not_confirm_a_lock_association() {
    let f = Environment::new("project");
    let user = f.write(USER, ORIGINAL);
    f.write(PROJECT, ORIGINAL);
    f.write(
        "project/skills-lock.json",
        br#"{"version":2,"skills":{"lint-basics":{"source":"example-org/skills","sourceType":"github"}}}"#,
    );
    report(f.run(&["snapshot"]));
    let baseline = f.baseline();
    let bytes = fs::read(&baseline).unwrap();
    let link = f.project.join(".claude/skills/existing-copy");
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    symlink(user.parent().unwrap(), &link).unwrap();
    assert!(report(f.run(&["review"])).contains("1 matches an already reviewed location"));

    let changes = f.run(&["changes"]);
    assert_eq!(changes.status.code(), Some(1));
    let text = String::from_utf8(changes.stdout).unwrap();
    assert!(text.contains("0 modified · 0 removed"));
    assert!(text.contains("Lock associations remain unverified"));
    let replace = f.run(&["snapshot", "--replace"]);
    assert_eq!(replace.status.code(), Some(1));
    assert!(
        String::from_utf8(replace.stderr)
            .unwrap()
            .contains("requires complete coverage")
    );
    assert_eq!(fs::read(baseline).unwrap(), bytes);
}

#[test]
fn incompatible_rules_leave_file_changes_available_but_never_confirm_finding_deltas() {
    let f = Environment::new("project");
    let skill = f.write(PROJECT, ORIGINAL);
    report(f.run(&["snapshot"]));
    let path = f.baseline();
    let original = fs::read_to_string(&path).unwrap();
    let legacy = original.replace(
        &format!("\"ruleset\":\"{}\"", zorki_core::rules::RULESET),
        "\"ruleset\":\"skills-v1\"",
    );
    assert_ne!(legacy, original);
    fs::write(&path, legacy.as_bytes()).unwrap();
    let legacy_on_disk = fs::read(&path).unwrap();
    let state = std::str::from_utf8(&legacy_on_disk).unwrap();
    assert_eq!(state.matches("\"ruleset\":\"skills-v1\"").count(), 1);
    assert_eq!(legacy_on_disk, legacy.as_bytes());
    fs::write(skill, CHANGED).unwrap();
    let output = f.run(&["changes"]);
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("1 modified"));
    assert!(text.contains("Findings are incomparable"));
    assert!(text.contains("Coverage: Partial"));
    assert!(!text.contains("SKL-002"));
    assert_eq!(fs::read(path).unwrap(), legacy_on_disk);
}

#[test]
fn default_store_paths_allow_read_only_comparison_and_deletion_without_collection() {
    let f = Environment::new("work");
    let xdg = f.temp.0.join("xdg-state");
    #[cfg(target_os = "linux")]
    let cases = [
        (None, f.home.join(".local/state/zorki")),
        (Some(&xdg), xdg.join("zorki")),
    ];
    #[cfg(target_os = "macos")]
    let cases = [(Some(&xdg), f.home.join("Library/Application Support/Zorki"))];

    for (xdg, store) in cases {
        let run = |args: &[&str]| {
            let mut command = f.command();
            command
                .env_remove("ZORKI_STATE_DIR")
                .env_remove("XDG_STATE_HOME");
            if let Some(path) = xdg {
                command.env("XDG_STATE_HOME", path);
            }
            command
                .args(args)
                .arg("--allow-redirected-output")
                .output()
                .unwrap()
        };
        report(run(&["snapshot", "--packages"]));
        let baseline = fs::read_dir(&store)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.extension().is_some_and(|ext| ext == "json"))
            .unwrap();
        let before = fs::read(&baseline).unwrap();
        let modified = fs::metadata(&baseline).unwrap().modified().unwrap();
        report(run(&["changes", "--packages"]));
        assert_eq!(fs::read(&baseline).unwrap(), before);
        assert_eq!(
            fs::metadata(&baseline).unwrap().modified().unwrap(),
            modified
        );

        let invalid = f.write("codex/config.toml", b"[SYNTHETIC_INVALID_TOML");
        let output = report(run(&["snapshot", "--packages", "--delete"]));
        assert_eq!(output, "Removed package baseline for User + Project.\n");
        assert!(!baseline.exists());
        assert!(!f.state.exists());
        fs::remove_file(invalid).unwrap();
    }
}

#[test]
fn gates_and_invalid_arguments_leave_state_untouched() {
    let f = Environment::new("project");
    f.write(PROJECT, CHANGED);
    for command in [
        ["snapshot", "--replace"],
        ["snapshot", "--delete"],
        ["changes", "--verbose"],
    ] {
        for ci in ["", "true"] {
            let output = f.command().env("CI", ci).args(command).output().unwrap();
            assert_eq!(output.status.code(), Some(1));
            assert!(failure(output).contains("--allow-redirected-output"));
            assert!(!f.state.exists());
        }
    }
    for args in [
        &["snapshot", "--replace", "--delete"][..],
        &["changes", "--project", ".", "--user-only"],
        &["--review", "snapshot"],
    ] {
        let output = f.run(args);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(!f.state.exists());
    }
    let inside = f
        .command()
        .env("ZORKI_STATE_DIR", f.project.join("state"))
        .args(["snapshot", "--allow-redirected-output"])
        .output()
        .unwrap();
    assert!(failure(inside).contains("outside the project"));
    assert!(!f.project.join("state").exists());
    for args in [&["--cli"][..], &["review"], &["demo", "--cli"]] {
        let result = f
            .command()
            .env("ZORKI_STATE_DIR", f.project.join("state"))
            .args(args)
            .arg("--allow-redirected-output")
            .output()
            .unwrap();
        report(result);
        assert!(!f.project.join("state").exists());
    }
}

#[test]
fn bad_state_or_incomplete_capture_cannot_replace_the_last_baseline() {
    let f = Environment::new("project");
    let skill = f.write(PROJECT, ORIGINAL);
    report(f.run(&["snapshot"]));
    let path = f.baseline();
    let original = fs::read(&path).unwrap();

    fs::write(&skill, b"---\nname: broken\nSome unterminated header").unwrap();
    let partial = f.run(&["snapshot", "--replace"]);
    assert_eq!(partial.status.code(), Some(1));
    assert!(
        String::from_utf8(partial.stdout)
            .unwrap()
            .contains("Coverage: Partial")
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    fs::write(&skill, ORIGINAL).unwrap();

    for broken in [
        "{SYNTHETIC_PARSER_MARKER".into(),
        String::from_utf8_lossy(&original).replace("\"schema\":1", "\"schema\":923"),
    ] {
        fs::write(&path, &broken).unwrap();
        for args in [&["changes"][..], &["snapshot", "--replace"]] {
            let error = failure(f.run(args));
            assert!(error.contains("baseline"));
            assert!(!error.contains("SYNTHETIC_PARSER_MARKER"));
            assert_eq!(fs::read(&path).unwrap(), broken.as_bytes());
        }
    }
    fs::write(&path, &original).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(failure(f.run(&["changes"])).contains("owner-only"));
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();

    let alias = f.temp.0.join("outside-baseline");
    fs::hard_link(&path, &alias).unwrap();
    assert!(failure(f.run(&["snapshot", "--replace"])).contains("singly linked"));
    fs::remove_file(&alias).unwrap();
    fs::rename(&path, &alias).unwrap();
    symlink(&alias, &path).unwrap();
    assert!(failure(f.run(&["snapshot", "--delete"])).contains("owner-only"));
    assert_eq!(fs::read(alias).unwrap(), original);
}

#[test]
fn concurrent_create_publishes_only_one_baseline_and_an_abandoned_stage_is_inert() {
    let f = Environment::new("project");
    let skill = f.write(PROJECT, ORIGINAL);
    let launch = || {
        f.command()
            .args(["snapshot", "--allow-redirected-output"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let a = launch();
    let b = launch();
    let results = [a.wait_with_output().unwrap(), b.wait_with_output().unwrap()];
    assert_eq!(
        results
            .iter()
            .filter(|result| result.status.success())
            .count(),
        1
    );
    let path = f.baseline();
    let original = fs::read(&path).unwrap();
    let pending = f.state.join(".pending-baseline");
    fs::write(&pending, b"{truncated update").unwrap();
    fs::set_permissions(&pending, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(report(f.run(&["changes"])).contains("No changes"));
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read(&pending).unwrap(), b"{truncated update");

    fs::write(skill, CHANGED).unwrap();
    report(f.run(&["snapshot", "--replace"]));
    assert_ne!(fs::read(&path).unwrap(), original);
    assert!(!pending.exists());
    assert_eq!(
        fs::metadata(&f.state).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn persisted_fields_and_terminal_output_exclude_raw_input() {
    let f = Environment::new("project");
    let folder = "project/.agents/skills/escape\u{202e}";
    let skill = f.write(&format!("{folder}/SKILL.md"), b"---\nname: example\ndescription: SYNTHETIC_DESCRIPTION\n---\nRead the $SYNTHETIC_API_KEY.\n");
    fs::write(f.codex.join("config.toml"), b"[mcp_servers.example]\ncommand = 'SYNTHETIC_COMMAND'\nargs = ['SYNTHETIC_ARGUMENT']\nenv = { SYNTHETIC_KEY = 'SYNTHETIC_VALUE' }\nenabled_tools = ['known-tool']\n").unwrap();
    report(f.run(&["snapshot"]));
    let contents = fs::read_to_string(f.baseline()).unwrap();
    assert!(contents.contains("known-tool"));
    assert!(!contents.contains("SYNTHETIC_"));
    assert!(!contents.contains(f.temp.0.to_str().unwrap()));
    assert_eq!(fs::read_dir(&f.state).unwrap().count(), 1);

    fs::write(skill, CHANGED).unwrap();
    let output = report(f.run(&["changes", "--verbose"]));
    assert!(output.contains(r"escape\u{202e}/SKILL.md"));
    assert!(!output.contains(['\u{202e}', '\u{1b}']));
    assert!(!output.contains("SYNTHETIC_"));
    assert!(!output.contains(f.temp.0.to_str().unwrap()));
}

#[test]
fn invalid_mcp_keeps_the_other_source_changes_and_withholds_removal() {
    let f = Environment::new("project");
    fs::write(
        f.codex.join("config.toml"),
        b"[mcp_servers.tracker]\ncommand = 'placeholder'\n",
    )
    .unwrap();
    f.write(
        "home/.cursor/mcp.json",
        br#"{"mcpServers":{"regular":{"command":"placeholder"}}}"#,
    );
    report(f.run(&["snapshot"]));
    fs::write(
        f.codex.join("config.toml"),
        b"not.toml = 'SYNTHETIC_CONFIG_PARSE",
    )
    .unwrap();
    fs::remove_file(f.home.join(Path::new(".cursor/mcp.json"))).unwrap();
    let output = f.run(&["changes"]);
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("0 modified · 1 removed · 1 unknown"));
    assert!(text.contains("UNKNOWN   MCP    tracker"));
    assert!(text.contains("REMOVED   MCP    regular"));
    assert!(!text.contains("SYNTHETIC_CONFIG_PARSE"));
}
