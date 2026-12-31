use std::fmt::Write as _;

use zorki_core::inventory::{
    InputIssue, LockMatch, LockStatus, MetadataIssue, Notice, Origin, ProjectScope, Resources,
    Scope, Skill, SkillId, SkillLocation, SourceId, SourceKind, build_inventory, inspect_skill,
};

const PROJECT: SourceId = SourceId::fixed(Scope::Project, SourceKind::Shared);
const USER: SourceId = SourceId::fixed(Scope::User, SourceKind::Shared);

fn skill(source: SourceId, folder: &str, bytes: Result<&[u8], InputIssue>) -> Skill {
    inspect_skill(
        SkillId {
            source,
            relative_path: format!("{folder}/SKILL.md").parse().unwrap(),
        },
        folder.into(),
        bytes,
        Resources {
            scripts: Ok(0),
            references: Ok(false),
            assets: Ok(false),
        },
    )
}

fn location(source: SourceId, skills: Vec<Skill>) -> SkillLocation {
    SkillLocation {
        source,
        label: ".agents/skills".into(),
        status: Ok(()),
        skills,
        notices: Vec::new(),
    }
}

#[test]
fn projects_only_leading_yaml_and_drops_the_body_and_other_metadata() {
    let candidate = skill(PROJECT, "example", Ok(
        b"\xef\xbb\xbf\r\n---\r\nname: example\r\ndescription: >\r\n  Verify the workspace\r\n  before a release.\r\nmetadata: {authorization: PRIVATE_SENTINEL}\r\n---\r\nPRIVATE_BODY \xff",
    ));
    assert_eq!(candidate.name(), "example");
    assert_eq!(
        candidate.description(),
        Some("Verify the workspace before a release.")
    );
    assert!(candidate.metadata().is_empty());
    assert!(!format!("{candidate:?}").contains("PRIVATE_"));
}

#[test]
fn missing_invalid_and_unreadable_metadata_are_distinct() {
    for (input, issue) in [
        (
            Ok(b"# instructions".as_slice()),
            MetadataIssue::MissingFrontmatter,
        ),
        (
            Ok(b"---\nname: [PRIVATE_SENTINEL\n---\n".as_slice()),
            MetadataIssue::InvalidFrontmatter,
        ),
        (
            Ok(b"---\n[alpha, beta]\n---\n".as_slice()),
            MetadataIssue::InvalidFrontmatter,
        ),
        (
            Ok(b"---\nname: &alias example\ndescription: *alias\n---\n".as_slice()),
            MetadataIssue::InvalidFrontmatter,
        ),
        (
            Ok(b"---\ndescription: Useful work\n---\n".as_slice()),
            MetadataIssue::MissingName,
        ),
        (
            Ok(b"---\nname: 42\ndescription: Useful work\n---\n".as_slice()),
            MetadataIssue::InvalidName,
        ),
        (
            Err(InputIssue::Unreadable),
            MetadataIssue::Read(InputIssue::Unreadable),
        ),
    ] {
        let candidate = skill(PROJECT, "fallback", input);
        assert!(candidate.metadata().contains(&issue), "{candidate:?}");
        assert_eq!(candidate.name(), "fallback");
        assert!(!format!("{candidate:?}").contains("PRIVATE_SENTINEL"));
    }
}

#[test]
fn trusted_display_projection_drops_sensitive_descriptions() {
    for bytes in [
        b"---\nname: example\ndescription: 'Authorization: Bearer GENERIC_SENTINEL'\n---\n".as_slice(),
        b"---\nname: example\ndescription: 'Open https://example.invalid/?access=GENERIC_SENTINEL'\n---\n".as_slice(),
        b"---\nname: example\ndescription: 'Read /Users/synthetic/GENERIC_SENTINEL'\n---\n".as_slice(),
    ] {
        let candidate = skill(USER, "example", Ok(bytes));
        assert_eq!(candidate.description(), None);
        assert_eq!(candidate.metadata(), vec![MetadataIssue::DescriptionOmitted]);
        assert!(!format!("{candidate:?}").contains("GENERIC_SENTINEL"));
    }
}

#[test]
fn same_name_keeps_scopes_separate_and_lock_evidence_is_project_only() {
    let bytes = b"---\nname: example\ndescription: Do useful work\n---\n";
    let lock = br#"{"version":2,"skills":{
        "example":{"sourceType":"github","source":"sample/skills","commit":"0011223344556677889900112233445566778899","skillPath":"/synthetic/private"},
        "stale":{"sourceType":"github","source":"https://account:PRIVATE@example.invalid/a?token=PRIVATE","commit":"/synthetic/private"}
    }}"#;
    let report = build_inventory(
        Vec::new(),
        ProjectScope::Selected,
        vec![
            location(PROJECT, vec![skill(PROJECT, "example", Ok(bytes))]),
            location(USER, vec![skill(USER, "example", Ok(bytes))]),
        ],
        Some(Ok(lock)),
    );
    assert_eq!(report.same_names()[0].skills.len(), 2);
    assert_eq!(report.same_names()[0].location_count(), 2);
    assert_eq!(
        report.inputs().groups()[0].skills[0].origin(),
        &Origin::User
    );
    let Origin::LockFile(origin) = &report.inputs().groups()[1].skills[0].origin() else {
        panic!("missing evidence")
    };
    assert_eq!(origin.repository.as_deref(), Some("sample/skills"));
    assert_eq!(origin.commit.as_deref(), Some("001122334455"));
    let LockStatus::Read { entries, .. } = &report.lock() else {
        panic!("missing lock")
    };
    assert_eq!(entries[1].state, LockMatch::NoSkill);
    assert_eq!(entries[1].evidence.repository, None);
    assert!(!format!("{report:?}").contains("/synthetic/private"));
    assert!(!format!("{report:?}").contains("PRIVATE"));
}

#[test]
fn ambiguous_entries_and_incomplete_coverage_do_not_imply_absence() {
    let bytes = b"---\nname: duplicate\ndescription: Do useful work\n---\n";
    let location = location(
        PROJECT,
        vec![
            skill(PROJECT, "first", Ok(bytes)),
            skill(PROJECT, "second", Ok(bytes)),
            skill(PROJECT, "denied", Err(InputIssue::Unreadable)),
        ],
    );
    let lock = br#"{"version":2,"skills":{"duplicate":{},"unverified":{}}}"#;
    let report = build_inventory(
        Vec::new(),
        ProjectScope::WorkingDirectory,
        vec![location],
        Some(Ok(lock)),
    );
    let LockStatus::Read { entries, .. } = &report.lock() else {
        panic!("missing lock")
    };
    assert_eq!(entries[0].state, LockMatch::Ambiguous);
    assert_eq!(entries[1].state, LockMatch::Unverified);
    assert!(report.partial_coverage());
    assert_eq!(
        report.inputs().groups()[0].skills[1].origin(),
        &Origin::Ambiguous
    );
}

#[test]
fn lock_failure_and_unsupported_version_are_separate_safe_states() {
    for (input, expected) in [
        (
            Some(Ok(br#"{"version":2,"skills": "PRIVATE"#.as_slice())),
            "Invalid",
        ),
        (
            Some(Ok(
                br#"{"version":2,"skills":{"same":{},"same":{}}}"#.as_slice()
            )),
            "Invalid",
        ),
        (
            Some(Ok(br#"{"version":3}"#.as_slice())),
            "UnsupportedVersion",
        ),
        (
            Some(Ok(
                br#"{"version":2,"skills":{"example":["sample/skills","github",null]}}"#.as_slice(),
            )),
            "Invalid",
        ),
        (Some(Err(InputIssue::Unreadable)), "Unavailable(Unreadable)"),
        (None, "NotChecked"),
    ] {
        let report = build_inventory(Vec::new(), ProjectScope::Selected, Vec::new(), input);
        assert_eq!(format!("{:?}", report.lock()), expected);
    }
}

fn synthetic_lock_entries(count: usize) -> String {
    let mut entries = String::new();
    for index in 0..count {
        if index != 0 {
            entries.push(',');
        }
        write!(entries, r#""skill-{index:04}":{{}}"#).unwrap();
    }
    entries
}

#[test]
fn lock_accepts_exactly_4096_entries() {
    let entries = synthetic_lock_entries(4096);
    let input = format!(r#"{{"skills":{{{entries}}},"version":2}}"#);
    let report = build_inventory(
        Vec::new(),
        ProjectScope::Selected,
        Vec::new(),
        Some(Ok(input.as_bytes())),
    );
    let LockStatus::Read { entries, skipped } = report.lock() else {
        panic!("an exact fit must be accepted");
    };
    assert_eq!((entries.len(), *skipped), (4096, 0));
}

#[test]
fn lock_limit_stops_before_reading_entry_4097() {
    let entries = synthetic_lock_entries(4096);
    // Scanning this unfinished value as JSON would produce Invalid.
    let input = format!(r#"{{"version":2,"skills":{{{entries},"overflow":"UNFINISHED"#);
    assert!(input.len() < zorki_core::MAX_INPUT_BYTES);
    let report = build_inventory(
        Vec::new(),
        ProjectScope::Selected,
        Vec::new(),
        Some(Ok(input.as_bytes())),
    );
    assert!(matches!(
        report.lock(),
        LockStatus::Unavailable(InputIssue::EntryLimit)
    ));
}

#[test]
fn one_candidate_cannot_confirm_origin_when_another_name_was_unreadable() {
    let readable = b"---\nname: example\ndescription: Check the project\n---\n";
    let location = location(
        PROJECT,
        vec![
            skill(PROJECT, "example", Ok(readable)),
            skill(PROJECT, "unknown-name", Err(InputIssue::Unreadable)),
        ],
    );
    let lock =
        br#"{"version":2,"skills":{"example":{"source":"sample/skills","sourceType":"github"}}}"#;
    let report = build_inventory(
        Vec::new(),
        ProjectScope::Selected,
        vec![location],
        Some(Ok(lock)),
    );
    let LockStatus::Read { entries, .. } = &report.lock() else {
        panic!("missing lock");
    };
    assert_eq!(entries[0].state, LockMatch::Unverified);
    assert_eq!(
        report.inputs().groups()[0].skills[0].origin(),
        &Origin::Unverified
    );
}

#[test]
fn companion_link_does_not_obscure_a_known_skill_identity() {
    let readable = b"---\nname: example\ndescription: Check the project\n---\n";
    let mut location = location(PROJECT, vec![skill(PROJECT, "example", Ok(readable))]);
    location.notices.push(Notice {
        relative_path: Some("example/scripts".into()),
        issue: InputIssue::Link,
        affects_skill_identity: false,
    });
    let lock = br#"{"version":2,"skills":{"example":{}}}"#;
    let report = build_inventory(
        Vec::new(),
        ProjectScope::Selected,
        vec![location],
        Some(Ok(lock)),
    );
    let LockStatus::Read { entries, .. } = &report.lock() else {
        panic!("missing lock");
    };
    assert!(matches!(entries[0].state, LockMatch::Matched(_)));
    assert!(report.partial_coverage());
}

#[test]
fn unicode_names_are_normalized_without_changing_manifest_identity() {
    let folder = "проверка-и\u{306}";
    let canonical = "проверка-й";
    let manifest = format!("---\nname: {canonical}\ndescription: Check the project\n---\n");
    let candidate = skill(PROJECT, folder, Ok(manifest.as_bytes()));
    assert!(candidate.metadata().is_empty());
    assert_eq!(candidate.name(), canonical);
    assert_eq!(
        candidate.id().relative_path.as_str(),
        format!("{folder}/SKILL.md")
    );

    let lock = format!(
        r#"{{"version":2,"skills":{{"{folder}":{{"source":"sample/skills","sourceType":"github"}}}}}}"#
    );
    let report = build_inventory(
        Vec::new(),
        ProjectScope::Selected,
        vec![location(PROJECT, vec![candidate])],
        Some(Ok(lock.as_bytes())),
    );
    let Origin::LockFile(origin) = &report.inputs().groups()[0].skills[0].origin() else {
        panic!("missing evidence");
    };
    assert_eq!(origin.entry, canonical);
    assert_eq!(origin.repository.as_deref(), Some("sample/skills"));
}

#[test]
fn name_length_counts_unicode_characters() {
    let name = "я".repeat(64);
    let manifest = format!("---\nname: {name}\ndescription: Check the project\n---\n");
    let candidate = skill(PROJECT, &name, Ok(manifest.as_bytes()));
    assert!(candidate.metadata().is_empty());
    assert_eq!(candidate.name(), name);

    let manifest = format!("---\nname: {name}я\ndescription: Check the project\n---\n");
    let candidate = skill(PROJECT, &name, Ok(manifest.as_bytes()));
    assert_eq!(candidate.metadata(), vec![MetadataIssue::InvalidName]);
}
