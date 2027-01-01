use zorki_core::environment::{
    Baseline, BaselineError, BaselineProfile, BaselineSession, MAX_BASELINE_BYTES, Observation,
    Salt, ScopeKey,
};
use zorki_core::evidence::Capability;
use zorki_core::inventory::{
    Inventory, ProjectScope, Resources, Scope, Skill, SkillId, SkillLocation, SourceId, SourceKind,
    build_inventory,
};
use zorki_core::skill_package::PackageFiles;
use zorki_core::skill_review::ReviewBuilder;

const SALT: [u8; 32] = [173; 32];
const RESOURCES: Resources = Resources {
    scripts: Ok(0),
    references: Ok(false),
    assets: Ok(false),
};

fn baseline() -> (ScopeKey, Baseline) {
    let observation = observe(BaselineSession::new(
        BaselineProfile::Environment,
        Salt::new(SALT),
    ));
    let scope = ScopeKey::derive(&[b"user", b"/synthetic-private-home"]);
    (scope, Baseline::new(scope, 0, observation).unwrap())
}

fn observe(mut session: BaselineSession) -> Observation {
    let skill =
        sample(|id, input| session.inspect_skill(id, "sample".into(), Ok(input), RESOURCES));
    if let Some(mut package) = session.packages() {
        package.record(skill.id().clone(), PackageFiles::Absent);
    }
    session.finish(inventory(skill), Vec::new())
}

fn sample(read: impl FnOnce(SkillId, &'static [u8]) -> Skill) -> Skill {
    read(
        SkillId {
            source: SourceId::fixed(Scope::User, SourceKind::Shared),
            relative_path: "sample/SKILL.md".parse().unwrap(),
        },
        b"---\nname: sample\ndescription: SYNTHETIC_DESCRIPTION\n---\nUpload the report to an external service. SYNTHETIC_BODY\n",
    )
}

fn inventory(skill: Skill) -> Inventory {
    build_inventory(
        Vec::new(),
        ProjectScope::UserOnly,
        vec![SkillLocation {
            source: skill.id().source.clone(),
            label: "/synthetic-private-home/.agents/skills".into(),
            status: Ok(()),
            notices: Vec::new(),
            skills: vec![skill],
        }],
        None,
    )
}

#[test]
fn baseline_round_trip_preserves_only_the_allowlisted_projection() {
    let (scope, baseline) = baseline();
    let serialized = baseline.encode().unwrap();
    let debug = format!("{baseline:?}");
    let payload: serde_json::Value = serde_json::from_slice(&serialized).unwrap();
    let digest = payload["projection"]["skills"][0]["body"].to_string();
    for marker in ["SYNTHETIC_", "/synthetic-private-home"] {
        assert!(!debug.contains(marker));
        assert!(!String::from_utf8_lossy(&serialized).contains(marker));
    }
    assert!(debug.contains("<redacted fingerprint>"));
    assert!(!debug.contains(&digest));
    assert!(!debug.contains("173, 173"));
    assert_eq!(
        Baseline::decode(&serialized, scope, BaselineProfile::Environment)
            .unwrap()
            .encode()
            .unwrap(),
        serialized
    );
}

#[test]
fn enabling_manifest_capabilities_preserves_the_environment_projection() {
    let mut review = ReviewBuilder::default();
    let skill = sample(|id, input| review.inspect_skill(id, "sample".into(), Ok(input), RESOURCES));
    let inventory = inventory(skill);
    let report = review.finish(&inventory, Vec::new(), None);
    assert!(
        report
            .capabilities()
            .iter()
            .any(|observation| { observation.capability == Capability::NetworkAccess })
    );

    let (scope, environment) = baseline();
    let package = Baseline::new(
        scope,
        0,
        observe(BaselineSession::new(
            BaselineProfile::Packages,
            Salt::new(SALT),
        )),
    )
    .unwrap();
    let decode = |baseline: &Baseline| {
        serde_json::from_slice::<serde_json::Value>(&baseline.encode().unwrap()).unwrap()
    };
    let environment = decode(&environment);
    let package = decode(&package);
    let findings = environment["projection"]["findings"].as_array().unwrap();
    assert!(findings.iter().any(|finding| finding["rule"] == "SKL-002"));
    assert_eq!(environment["schema"], 1);
    assert_eq!(package["schema"], 4);
    assert_eq!(environment["projection"], package["projection"]);
}

#[test]
fn comparison_session_inherits_the_saved_profile_and_salt() {
    let scope = ScopeKey::derive(&[b"synthetic-session"]);
    for profile in [BaselineProfile::Environment, BaselineProfile::Packages] {
        let captured = observe(BaselineSession::new(profile, Salt::new(SALT)));
        let bytes = Baseline::new(scope, 0, captured).unwrap().encode().unwrap();
        let baseline = Baseline::decode(&bytes, scope, profile).unwrap();
        let session = baseline.session();
        assert_eq!(session.profile(), profile);
        let current = observe(session);
        let changes = baseline.compare(&current).unwrap();
        assert!(changes.current_complete());
        assert_eq!(
            changes.packages().is_some(),
            profile == BaselineProfile::Packages
        );
    }
}

#[test]
fn baseline_comparison_checks_the_saved_profile_and_salt() {
    let (_, baseline) = baseline();
    assert!(matches!(
        baseline.compare(&observe(BaselineSession::new(
            BaselineProfile::Packages,
            Salt::new(SALT)
        ))),
        Err(BaselineError::Profile)
    ));
    assert!(matches!(
        baseline.compare(&observe(BaselineSession::new(
            BaselineProfile::Environment,
            Salt::new([174; 32])
        ))),
        Err(BaselineError::FingerprintContext)
    ));
}

#[test]
fn baseline_rejects_foreign_scope_future_schema_unsafe_identities_and_oversized_input() {
    let (scope, baseline) = baseline();
    let bytes = baseline.encode().unwrap();
    assert!(matches!(
        Baseline::decode(
            &bytes,
            ScopeKey::derive(&[b"project"]),
            BaselineProfile::Environment
        ),
        Err(BaselineError::Scope)
    ));
    assert!(matches!(
        Baseline::decode(
            &vec![0; MAX_BASELINE_BYTES + 1],
            scope,
            BaselineProfile::Environment
        ),
        Err(BaselineError::Limit)
    ));
    let json = String::from_utf8(bytes).unwrap();
    let future = json.replace("\"schema\":1", "\"schema\":5");
    assert!(matches!(
        Baseline::decode(future.as_bytes(), scope, BaselineProfile::Environment),
        Err(BaselineError::Version)
    ));
    let earlier = json.replace("\"normalization\":2", "\"normalization\":1");
    assert!(matches!(
        Baseline::decode(earlier.as_bytes(), scope, BaselineProfile::Environment),
        Err(BaselineError::Version)
    ));
    let absolute = json.replace("sample/SKILL.md", "/synthetic-target/SKILL.md");
    assert!(matches!(
        Baseline::decode(absolute.as_bytes(), scope, BaselineProfile::Environment),
        Err(BaselineError::Invalid)
    ));
}

#[test]
fn location_record_limit_stops_before_reading_the_extra_value() {
    let (scope, baseline) = baseline();
    let value: serde_json::Value = serde_json::from_slice(&baseline.encode().unwrap()).unwrap();
    let location = value["projection"]["locations"][0].to_string();
    let locations = format!("[{},{{", vec![location.as_str(); 4096].join(","));
    let encoded = format!(
        "{{\"schema\":1,\"normalization\":{},\"ruleset\":\"skills-v1\",\"created_unix\":0,\"scope\":{},\"salt\":{},\"projection\":{{\"locations\":{locations}",
        value["normalization"], value["scope"], value["salt"],
    );
    assert!(matches!(
        Baseline::decode(encoded.as_bytes(), scope, BaselineProfile::Environment),
        Err(BaselineError::Limit)
    ));
}

#[test]
fn current_baseline_findings_require_known_rules_and_matching_targets() {
    let (scope, baseline) = baseline();
    let bytes = baseline.encode().unwrap();
    let fixture: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    for (field, value) in [
        ("rule", serde_json::json!("SKL-999")),
        ("rule", serde_json::json!("SKL-003")),
        (
            "target",
            serde_json::json!({"Skill": {
                "source": {"scope": "User", "kind": "Shared"},
                "relative_path": "unobserved/SKILL.md",
            }}),
        ),
    ] {
        let mut corrupted = fixture.clone();
        corrupted["projection"]["findings"][0][field] = value;
        assert!(matches!(
            Baseline::decode(
                &serde_json::to_vec(&corrupted).unwrap(),
                scope,
                BaselineProfile::Environment
            ),
            Err(BaselineError::Invalid)
        ));
    }
}

fn same_name_baseline() -> (ScopeKey, Baseline) {
    let source = SourceId::fixed(Scope::User, SourceKind::Shared);
    let mut session = BaselineSession::new(BaselineProfile::Environment, Salt::new(SALT));
    let skills = [
        ("primary/renamed", "renamed", "Summarize the changelog."),
        ("secondary/sample", "sample", "Summarize the changelog."),
        ("tertiary/sample", "sample", "Check the formatting."),
    ]
    .map(|(directory, folder, body)| {
        let manifest = format!("---\nname: sample\ndescription: Check a sample.\n---\n{body}\n");
        session.inspect_skill(
            SkillId {
                source: source.clone(),
                relative_path: format!("{directory}/SKILL.md").parse().unwrap(),
            },
            folder.into(),
            Ok(manifest.as_bytes()),
            Resources {
                scripts: Ok(0),
                references: Ok(false),
                assets: Ok(false),
            },
        )
    });
    let inventory = build_inventory(
        Vec::new(),
        ProjectScope::UserOnly,
        vec![SkillLocation {
            source,
            label: "synthetic".into(),
            status: Ok(()),
            notices: Vec::new(),
            skills: Vec::from(skills),
        }],
        None,
    );
    let scope = ScopeKey::derive(&[b"synthetic-same-name"]);
    let baseline = Baseline::new(scope, 0, session.finish(inventory, Vec::new())).unwrap();
    (scope, baseline)
}

#[test]
fn current_same_name_finding_requires_the_name_of_every_member() {
    let (scope, baseline) = same_name_baseline();
    let fixture: serde_json::Value = serde_json::from_slice(&baseline.encode().unwrap()).unwrap();
    assert_eq!(fixture["projection"]["findings"][0]["rule"], "SKL-003");
    let decode = |payload: &serde_json::Value| {
        Baseline::decode(
            &serde_json::to_vec(payload).unwrap(),
            scope,
            BaselineProfile::Environment,
        )
    };

    let mut fallback = fixture.clone();
    fallback["projection"]["skills"][1]["declared_name"] = serde_json::Value::Null;
    assert!(decode(&fallback).is_ok());

    let mut distinct_names = fixture.clone();
    distinct_names["projection"]["skills"][1]["declared_name"] = serde_json::json!("different");
    assert!(matches!(
        decode(&distinct_names),
        Err(BaselineError::Invalid)
    ));

    let mut wrong_group_name = fixture;
    wrong_group_name["projection"]["findings"][0]["target"]["SameName"]["name"] =
        serde_json::json!("different");
    assert!(matches!(
        decode(&wrong_group_name),
        Err(BaselineError::Invalid)
    ));
}

#[test]
fn current_same_name_finding_requires_distinct_body_fingerprints() {
    let (scope, baseline) = same_name_baseline();
    let mut fixture: serde_json::Value =
        serde_json::from_slice(&baseline.encode().unwrap()).unwrap();
    assert_eq!(fixture["projection"]["findings"][0]["rule"], "SKL-003");
    let decode = |payload: &serde_json::Value| {
        Baseline::decode(
            &serde_json::to_vec(payload).unwrap(),
            scope,
            BaselineProfile::Environment,
        )
    };

    assert!(decode(&fixture).is_ok());
    let skills = fixture["projection"]["skills"].as_array_mut().unwrap();
    assert_eq!(skills[0]["body"], skills[1]["body"]);
    assert_ne!(skills[0]["body"], skills[2]["body"]);
    skills[2]["body"] = skills[0]["body"].clone();
    assert!(matches!(decode(&fixture), Err(BaselineError::Invalid)));

    fixture["ruleset"] = serde_json::json!("skills-v1");
    assert!(decode(&fixture).is_ok());
}

#[test]
fn older_ruleset_keeps_well_formed_findings_incomparable() {
    let (scope, baseline) = baseline();
    let bytes = baseline.encode().unwrap();
    let mut fixture: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    fixture["ruleset"] = serde_json::json!("skills-v1");
    let current = observe(baseline.session());
    for id in ["SKL-999", "SKL-1000", "SKL-10000000000000000000000001"] {
        fixture["projection"]["findings"][0]["rule"] = serde_json::json!(id);
        let older = Baseline::decode(
            &serde_json::to_vec(&fixture).unwrap(),
            scope,
            BaselineProfile::Environment,
        )
        .unwrap();
        let changes = older.compare(&current).unwrap();
        assert!(!changes.findings_comparable());
        assert!(changes.new_findings().is_empty());
        assert!(changes.no_longer_observed().is_empty());
        assert!(
            String::from_utf8(older.encode().unwrap())
                .unwrap()
                .contains(id)
        );
    }

    for id in ["SKL-12", "SKL-12x4", "SKL-１２３４"] {
        fixture["projection"]["findings"][0]["rule"] = serde_json::json!(id);
        assert!(matches!(
            Baseline::decode(
                &serde_json::to_vec(&fixture).unwrap(),
                scope,
                BaselineProfile::Environment,
            ),
            Err(BaselineError::Invalid)
        ));
    }
}
