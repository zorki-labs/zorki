#[path = "input_registry/coverage.rs"]
mod coverage;

use zorki_core::coverage::InspectionReason as Reason;
use zorki_core::environment::{
    Area, Baseline, BaselineError, BaselineProfile, BaselineSession, Change, Observation, Salt,
    ScopeKey, SkillField,
};
use zorki_core::evidence::Capability;
use zorki_core::inventory::{
    ArtifactIdRef, ArtifactKind, InputIssue, Notice, ProjectScope, RelativePath, Resources, Scope,
    Skill, SkillId, SkillLocation, SourceId, SourceKind, build_inventory,
};
use zorki_core::skill_package::PackageFiles;
use zorki_core::skill_review::ReviewBuilder;

const NESTED_MANIFEST: &str = "bundles/work/skills/review/SKILL.md";
const MANIFEST: &[u8] =
    b"---\nname: review\ndescription: PRIVATE_DESCRIPTION\n---\nReview the synthetic example.\n";
const NETWORK_MANIFEST: &[u8] =
    b"---\nname: review\ndescription: Check a synthetic example.\n---\nUpload the report to an external service.\n";
const SCRIPT_MANIFEST: &[u8] =
    b"---\nname: review\ndescription: Check a synthetic example.\n---\nRun the script audit.py.\n";
const SALT: [u8; 32] = [221; 32];

fn source(instance: usize) -> SourceId {
    let path = format!("plugins/cache/marketplace-{instance}/github/1.0.0/skills");
    SourceId::anchored(Scope::User, SourceKind::CodexHome, path.parse().unwrap())
}

fn session(profile: BaselineProfile) -> BaselineSession {
    BaselineSession::new(profile, Salt::new(SALT))
}

fn group(source: SourceId, skills: Vec<Skill>) -> SkillLocation {
    SkillLocation {
        source,
        label: "/synthetic-private-home/skill-root".into(),
        status: Ok(()),
        notices: Vec::new(),
        skills,
    }
}

fn skill(builder: &mut BaselineSession, source: &SourceId, path: &str) -> Skill {
    skill_with_manifest(builder, source, path, MANIFEST)
}

fn skill_with_manifest(
    builder: &mut BaselineSession,
    source: &SourceId,
    path: &str,
    manifest: &[u8],
) -> Skill {
    builder.inspect_skill(
        manifest_id(source, path),
        "review".into(),
        Ok(manifest),
        RESOURCES,
    )
}

const RESOURCES: Resources = Resources {
    scripts: Err(InputIssue::NotChecked),
    references: Err(InputIssue::NotChecked),
    assets: Err(InputIssue::NotChecked),
};

fn manifest_id(source: &SourceId, path: &str) -> SkillId {
    SkillId {
        source: source.clone(),
        relative_path: path.parse().unwrap(),
    }
}

fn review_skill(builder: &mut ReviewBuilder, source: &SourceId, path: &str, body: &[u8]) -> Skill {
    builder.inspect_skill(
        manifest_id(source, path),
        "review".into(),
        Ok(body),
        RESOURCES,
    )
}

fn observe(groups: Vec<SkillLocation>, session: BaselineSession) -> Observation {
    let inventory = build_inventory(Vec::new(), ProjectScope::UserOnly, groups, None);
    session.finish(inventory, Vec::new())
}

fn baseline_key() -> ScopeKey {
    ScopeKey::derive(&[b"synthetic-input-registry"])
}

#[test]
fn same_kind_and_manifest_path_are_distinct_across_source_instances() {
    let mut review = session(BaselineProfile::Environment);
    let groups = (0..10)
        .rev()
        .map(|index| {
            let source = source(index);
            let skill = skill(&mut review, &source, NESTED_MANIFEST);
            group(source, vec![skill])
        })
        .collect();
    let inventory = build_inventory(Vec::new(), ProjectScope::UserOnly, groups, None);
    let groups = inventory.inputs().groups();
    assert_eq!(groups.len(), 10);
    assert!(
        groups
            .iter()
            .enumerate()
            .all(|(index, group)| group.source == source(index))
    );
    assert_eq!(inventory.same_names()[0].location_count(), 10);
    let first = &groups[0].skills[0].id();
    let second = &groups[1].skills[0].id();
    assert_eq!(first.relative_path, second.relative_path);
    assert_eq!(first.directory(), Some("bundles/work/skills/review"));
    assert_eq!(inventory.inputs().skill(second).unwrap().id(), *second);
    let manifest = ArtifactIdRef::manifest(first);
    let script = ArtifactIdRef::script(first, "scripts/check.py").unwrap();
    assert_eq!(manifest.kind(), ArtifactKind::SkillManifest);
    assert_eq!(script.kind(), ArtifactKind::SkillScript);
    assert_ne!(
        script,
        ArtifactIdRef::script(second, "scripts/check.py").unwrap()
    );

    let observation = review.finish(inventory, Vec::new());
    let key = baseline_key();
    let bytes = Baseline::new(key, 0, observation)
        .unwrap()
        .encode()
        .unwrap();
    let baseline = Baseline::decode(&bytes, key, BaselineProfile::Environment).unwrap();
    assert_eq!(baseline.encode().unwrap(), bytes);
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        json["projection"]["locations"].as_array().unwrap().len(),
        10
    );
    assert_eq!(
        json["projection"]["locations"][0]["source"]["anchor"],
        "plugins/cache/marketplace-0/github/1.0.0/skills"
    );
    for marker in ["/synthetic-private-home", "PRIVATE_DESCRIPTION"] {
        assert!(!String::from_utf8_lossy(&bytes).contains(marker));
        assert!(!format!("{baseline:?}").contains(marker));
    }

    let mut forged = json;
    forged["projection"]["locations"][0]["source"]["anchor"] = "../outside".into();
    assert!(matches!(
        Baseline::decode(
            &serde_json::to_vec(&forged).unwrap(),
            key,
            BaselineProfile::Environment
        ),
        Err(BaselineError::Invalid)
    ));
}

#[test]
fn unobserved_source_and_unreadable_ancestor_do_not_establish_absence() {
    let sources = [source(0), source(1), source(2)];
    let mut first_review = session(BaselineProfile::Environment);
    let groups = sources
        .iter()
        .map(|source| {
            group(
                source.clone(),
                vec![skill(&mut first_review, source, NESTED_MANIFEST)],
            )
        })
        .collect();
    let saved = Baseline::new(baseline_key(), 0, observe(groups, first_review)).unwrap();

    let mut unreadable_ancestor = group(sources[1].clone(), Vec::new());
    unreadable_ancestor.notices.push(Notice {
        relative_path: Some("bundles/work".into()),
        issue: InputIssue::Unreadable,
        affects_skill_identity: true,
    });
    let missing = SkillLocation {
        status: Err(InputIssue::Missing),
        ..group(sources[2].clone(), Vec::new())
    };
    let current = observe(
        vec![unreadable_ancestor, missing],
        session(BaselineProfile::Environment),
    );
    let report = saved.compare(&current).unwrap();
    assert!(report.partial());
    assert_eq!(report.count(Change::Unknown), 2);
    assert_eq!(report.count(Change::Removed), 1);
    assert!(report.gaps().iter().any(|gap| {
        matches!(&gap.area, Area::Skills(source, None) if source == &sources[0])
            && matches!(gap.reason(), Reason::Input(InputIssue::NotChecked))
    }));
    assert_eq!(report.skills()[2].skill().unwrap().id.source, sources[2]);
    assert_eq!(report.skills()[2].change, Change::Removed);
}

#[test]
fn conflicting_identities_leave_only_their_own_groups_unavailable() {
    let mut review = ReviewBuilder::default();
    let duplicated_source = source(0);
    let duplicated_input = source(1);
    let valid_source = source(2);
    let artifact = review_skill(&mut review, &duplicated_input, NESTED_MANIFEST, MANIFEST);
    let valid = review_skill(
        &mut review,
        &valid_source,
        NESTED_MANIFEST,
        NETWORK_MANIFEST,
    );
    let valid_id = valid.id().clone();
    let locations = vec![
        group(duplicated_source.clone(), Vec::new()),
        group(valid_source, vec![valid]),
        group(duplicated_source.clone(), Vec::new()),
        group(
            duplicated_input.clone(),
            vec![
                artifact,
                review_skill(&mut review, &duplicated_input, NESTED_MANIFEST, MANIFEST),
            ],
        ),
        group(
            source(3),
            vec![review_skill(
                &mut review,
                &source(2),
                NESTED_MANIFEST,
                SCRIPT_MANIFEST,
            )],
        ),
    ];
    let inventory = build_inventory(Vec::new(), ProjectScope::UserOnly, locations, None);
    for source in [duplicated_source, duplicated_input, source(3)] {
        let rejected = inventory.inputs().source(&source).unwrap();
        assert_eq!(rejected.status, Err(InputIssue::AmbiguousIdentity));
        assert!(rejected.skills.is_empty());
    }
    assert!(inventory.inputs().skill(&valid_id).is_some());

    let report = review.finish(&inventory, Vec::new(), None);
    assert_eq!(report.bodies_reviewed(), 1);
    let [capability] = report.capabilities() else {
        panic!("expected the accepted manifest's capability");
    };
    assert_eq!(capability.skill, valid_id);
    assert_eq!(capability.capability, Capability::NetworkAccess);
    let [finding] = report.findings() else {
        panic!("expected the accepted manifest's finding");
    };
    assert_eq!(finding.rule_id().as_str(), "SKL-002");
}

#[test]
fn matching_manifest_ids_do_not_transfer_review_evidence_between_builders() {
    let source = source(0);
    let mut first = ReviewBuilder::default();
    let mut second = ReviewBuilder::default();
    let foreign = review_skill(&mut first, &source, NESTED_MANIFEST, SCRIPT_MANIFEST);
    let local = review_skill(&mut second, &source, NESTED_MANIFEST, NETWORK_MANIFEST);
    assert_eq!(local.id(), foreign.id());
    assert!(second.body_reviewed(&local));
    assert!(!second.body_reviewed(&foreign));
}

fn observe_project(
    additional_source: Option<SkillLocation>,
    manifest: &[u8],
    repository: &str,
    profile: BaselineProfile,
) -> Observation {
    let mut review = session(profile);
    let shared = SourceId::fixed(Scope::Project, SourceKind::Shared);
    let skill = skill_with_manifest(&mut review, &shared, "review/SKILL.md", manifest);
    let id = skill.id().clone();
    let mut groups = vec![group(shared, vec![skill])];
    groups.extend(additional_source);
    let lock = format!(
        r#"{{"version":2,"skills":{{"review":{{"source":"synthetic/{repository}","sourceType":"github"}}}}}}"#
    );
    let inventory = build_inventory(
        Vec::new(),
        ProjectScope::Selected,
        groups,
        Some(Ok(lock.as_bytes())),
    );
    if let Some(mut packages) = review.packages() {
        packages.record(id, PackageFiles::Absent);
    }
    review.finish(inventory, Vec::new())
}

#[test]
fn omitted_project_source_withholds_origin_in_both_comparison_profiles() {
    let anchor = SourceId::anchored(
        Scope::Project,
        SourceKind::Cursor,
        "plugins/secondary".parse().unwrap(),
    );
    for profile in [BaselineProfile::Environment, BaselineProfile::Packages] {
        let baseline = Baseline::new(
            baseline_key(),
            0,
            observe_project(
                Some(group(anchor.clone(), Vec::new())),
                MANIFEST,
                "before",
                profile,
            ),
        )
        .unwrap();

        let only_origin = observe_project(None, MANIFEST, "after", profile);
        let report = baseline.compare(&only_origin).unwrap();
        assert!(report.skills().is_empty());
        assert!(
            report
                .packages()
                .is_none_or(|packages| packages.skills().is_empty())
        );
        assert!(report.gaps().iter().any(|gap| {
            matches!(&gap.area, Area::Skills(source, None) if source == &anchor)
                && matches!(gap.reason(), Reason::Input(InputIssue::NotChecked))
        }));

        let body_and_origin = observe_project(None, NETWORK_MANIFEST, "after", profile);
        let report = baseline.compare(&body_and_origin).unwrap();
        let [changed] = report.skills() else {
            panic!("expected a confirmed body change");
        };
        assert_eq!(changed.fields, [SkillField::Body]);
        assert!(changed.after.as_ref().unwrap().origin.is_none());
        assert!(changed.before.unwrap().origin.is_some());
        if let Some(packages) = report.packages() {
            let [changed] = packages.skills() else {
                panic!("expected a confirmed package change");
            };
            assert_eq!(changed.fields, [SkillField::Body]);
            assert!(changed.after.as_ref().unwrap().origin.is_none());
        }

        let absent = SkillLocation {
            status: Err(InputIssue::Missing),
            ..group(anchor.clone(), Vec::new())
        };
        let current = observe_project(Some(absent), NETWORK_MANIFEST, "after", profile);
        let report = baseline.compare(&current).unwrap();
        assert!(!report.partial());
        assert_eq!(
            report.skills()[0].fields,
            [SkillField::Body, SkillField::Origin]
        );
        assert_eq!(
            report.skills()[0]
                .after
                .as_ref()
                .unwrap()
                .origin
                .as_ref()
                .unwrap()
                .repository
                .as_deref(),
            Some("synthetic/after"),
        );
    }
}

#[test]
fn relative_paths_reject_ambiguous_components_at_construction_and_decode() {
    for unsafe_path in [
        "",
        "/tmp/input",
        "a//b",
        "a/.",
        "a/../b",
        "C:/file",
        "a\\b",
        "a\0b",
        "a/",
    ] {
        assert!(RelativePath::new(unsafe_path).is_err());
        assert!(serde_json::from_value::<RelativePath>(unsafe_path.into()).is_err());
    }
    assert!(RelativePath::new(&"a".repeat(4097)).is_err());
    assert_eq!(
        RelativePath::new("проверка/SKILL.md").unwrap().as_str(),
        "проверка/SKILL.md"
    );
}
