use zorki_core::coverage::Problem;
use zorki_core::coverage::{
    InspectionKind as Kind, InspectionOutcome as Outcome, InspectionReason as Reason,
    InspectionTarget as Target,
};
use zorki_core::environment::{
    Baseline, BaselineError, BaselineProfile, BaselineSession, CapabilitySource, CapturedScript,
    Change, Observation, PackageCapture, Salt, ScopeKey,
};
use zorki_core::evidence::Language;
use zorki_core::inventory::{
    ArtifactIdRef, AssistantConfiguration, ConfigurationIssue, InputIssue, Notice, ProjectScope,
    Resources, Scope, Skill, SkillId, SkillLocation, SourceId, SourceKind, build_inventory,
    inspect_skill,
};
use zorki_core::mcp::Format;
use zorki_core::skill_package::{
    OutsideCode, OutsideKind, PackageFiles, Script, ScriptOutcome, inspect,
};
use zorki_core::skill_review::ReviewBuilder;

const MANIFEST: &[u8] =
    b"---\nname: example\ndescription: Check a sample.\n---\nReview the synthetic example.\n";
const NETWORK: &[u8] = b"curl example.invalid/PRIVATE_TARGET\n";
const RESOURCES: Resources = Resources {
    scripts: Err(InputIssue::NotChecked),
    references: Err(InputIssue::NotChecked),
    assets: Err(InputIssue::NotChecked),
};

fn location(scope: Scope, skills: Vec<Skill>) -> SkillLocation {
    SkillLocation {
        source: SourceId::fixed(scope, SourceKind::Shared),
        label: "/synthetic-private-home/skills".into(),
        status: Ok(()),
        notices: Vec::new(),
        skills,
    }
}

fn id(scope: Scope) -> SkillId {
    SkillId {
        source: SourceId::fixed(scope, SourceKind::Shared),
        relative_path: "example/SKILL.md".parse().unwrap(),
    }
}

fn script(path: &str, bytes: &[u8]) -> Script {
    Script {
        path: path.into(),
        outcome: ScriptOutcome::Inspected(inspect(Language::Shell, bytes).unwrap()),
    }
}

fn outcomes(records: &[zorki_core::coverage::InspectionRecord<'_>], kind: Kind) -> Vec<Outcome> {
    records
        .iter()
        .filter(|record| record.operation == kind)
        .map(|record| record.outcome)
        .collect()
}

#[test]
fn review_records_completed_partial_and_out_of_scope_checks() {
    let mut review = ReviewBuilder::default();
    let skill = review.inspect_skill(
        SkillId::selected_package(),
        "example".into(),
        Ok(MANIFEST),
        RESOURCES,
    );
    let mut outside = OutsideCode::default();
    outside.observe("src/PRIVATE_MODULE.ts", OutsideKind::File);
    let inspection = review.finish_selected(
        skill,
        PackageFiles::Listed(vec![
            script("scripts/network.sh", NETWORK),
            script(
                "scripts/partial.sh",
                &[NETWORK, b"printf 'PRIVATE_PARSER\n"].concat(),
            ),
            Script {
                path: "scripts/linked.py".into(),
                outcome: ScriptOutcome::Skipped(Problem::Input(InputIssue::Link)),
            },
            Script {
                path: "scripts/notes.txt".into(),
                outcome: ScriptOutcome::Unsupported,
            },
            Script {
                path: "scripts/run.js".into(),
                outcome: ScriptOutcome::UnanalyzedCode,
            },
            Script {
                path: "scripts/nested".into(),
                outcome: ScriptOutcome::Nested,
            },
        ]),
        outside,
    );
    let records: Vec<_> = inspection.review().inspection_records().collect();
    for operation in [
        Kind::ManifestBody,
        Kind::ManifestCapabilities,
        Kind::ScriptDirectory,
    ] {
        assert_eq!(outcomes(&records, operation), [Outcome::Completed]);
    }
    assert_eq!(
        outcomes(&records, Kind::PackageNames),
        [Outcome::OutOfScope(Reason::CodeOutsideScripts)],
    );
    assert_eq!(
        outcomes(&records, Kind::ScriptAnalysis(Some(Language::Shell))),
        [
            Outcome::Completed,
            Outcome::Partial(Reason::Script(Problem::MalformedSyntax))
        ],
    );
    assert_eq!(
        outcomes(&records, Kind::ScriptAnalysis(None)),
        [
            Outcome::OutOfScope(Reason::UnsupportedScript),
            Outcome::OutOfScope(Reason::UnanalyzedCode),
            Outcome::OutOfScope(Reason::NestedScriptDirectory),
        ],
    );
    assert!(records.iter().any(|record| {
        record.operation == Kind::ScriptAnalysis(Some(Language::Python))
            && record.outcome == Outcome::Skipped(Reason::Script(Problem::Input(InputIssue::Link)))
            && matches!(record.target, Target::Artifact(artifact) if artifact.relative_path() == "scripts/linked.py")
    }));
    assert!(!format!("{records:?}").contains("PRIVATE_"));
}

#[test]
fn inventory_records_failures_and_provenance_by_scope() {
    let project = location(
        Scope::Project,
        vec![inspect_skill(
            id(Scope::Project),
            "example".into(),
            Ok(MANIFEST),
            RESOURCES,
        )],
    );
    let mut user = location(
        Scope::User,
        vec![inspect_skill(
            id(Scope::User),
            "example".into(),
            Err(InputIssue::Unreadable),
            RESOURCES,
        )],
    );
    user.notices.push(Notice {
        relative_path: Some("linked".into()),
        issue: InputIssue::Link,
        affects_skill_identity: true,
    });
    user.notices.push(Notice {
        relative_path: Some("/PRIVATE_TARGET".into()),
        issue: InputIssue::UnsafeEntry,
        affects_skill_identity: true,
    });
    let inventory = build_inventory(
        vec![AssistantConfiguration {
            format: Format::CodexToml,
            location: "synthetic",
            result: Err(ConfigurationIssue::Read),
        }],
        ProjectScope::Selected,
        vec![project, user],
        Some(Ok(br#"{"version":2,"skills":{"example":{"source":"synthetic/example","sourceType":"github"}}}"#)),
    );
    let records: Vec<_> = inventory.inspection_records().collect();
    assert_eq!(
        outcomes(&records, Kind::McpConfiguration),
        [Outcome::Failed(Reason::Input(InputIssue::Unreadable))],
    );
    let metadata = outcomes(&records, Kind::ManifestMetadata);
    assert!(metadata.contains(&Outcome::Failed(Reason::Input(InputIssue::Unreadable))));
    let entries = outcomes(&records, Kind::SkillEntry);
    assert_eq!(entries.len(), 2);
    assert!(
        entries
            .iter()
            .all(|outcome| matches!(outcome, Outcome::Skipped(_)))
    );
    let provenance = outcomes(&records, Kind::Provenance);
    assert!(provenance.contains(&Outcome::Completed));
    assert!(provenance.contains(&Outcome::OutOfScope(Reason::NotRequested)));
    assert!(inventory.partial_coverage());
    let debug = format!("{records:?}");
    assert!(!debug.contains("/synthetic-private-home"));
    assert!(!debug.contains("PRIVATE_TARGET"));
}

#[test]
fn known_manifest_body_and_capability_checks_keep_their_artifact_in_both_views() {
    let salt = Salt::new([173; 32]);
    let first = id(Scope::Project);
    let unreadable = SkillId {
        relative_path: "unreadable/SKILL.md".parse().unwrap(),
        ..first.clone()
    };
    let quiet = SkillId {
        relative_path: "quiet/SKILL.md".parse().unwrap(),
        ..first.clone()
    };
    let manifest = [MANIFEST, b"Upload the report to an external service.\n"].concat();
    let manifests = [
        (&first, Ok(manifest.as_slice())),
        (&unreadable, Err(InputIssue::Unreadable)),
        (&quiet, Ok(MANIFEST)),
    ];
    let inventory = |skills| {
        build_inventory(
            Vec::new(),
            ProjectScope::Selected,
            vec![location(Scope::Project, skills)],
            None,
        )
    };
    let mut review = ReviewBuilder::default();
    let skills = manifests
        .into_iter()
        .map(|(id, input)| review.inspect_skill(id.clone(), "example".into(), input, RESOURCES))
        .collect();
    let report = review.finish(&inventory(skills), Vec::new(), None);
    assert!(!report.capabilities().is_empty());

    let mut session = BaselineSession::new(BaselineProfile::Packages, salt);
    let skills = manifests
        .into_iter()
        .map(|(id, input)| session.inspect_skill(id.clone(), "example".into(), input, RESOURCES))
        .collect();
    let mut packages = session.packages().unwrap();
    for id in [&first, &quiet] {
        packages.record(id.clone(), PackageFiles::Absent);
    }
    packages.record(unreadable.clone(), PackageFiles::ManifestUnavailable);
    let observation = session.finish(inventory(skills), Vec::new());

    let body_checks = |kind| matches!(kind, Kind::ManifestBody | Kind::ManifestCapabilities);
    let review_checks: Vec<_> = report
        .inspection_records()
        .filter(|record| body_checks(record.operation))
        .collect();
    let snapshot_checks: Vec<_> = observation
        .inspection_records()
        .filter(|record| body_checks(record.operation))
        .collect();
    assert_eq!(review_checks, snapshot_checks);
    for kind in [Kind::ManifestBody, Kind::ManifestCapabilities] {
        let checks = outcomes(&snapshot_checks, kind);
        assert_eq!(checks.len(), 3);
        assert_eq!(
            checks.iter().filter(|check| check.is_completed()).count(),
            2
        );
    }

    let artifact = Target::Artifact(ArtifactIdRef::manifest(&unreadable));
    let reason = Reason::Body(zorki_core::coverage::SkipReason::Input(
        InputIssue::Unreadable,
    ));
    for (operation, outcome) in [
        (Kind::ManifestBody, Outcome::Failed(reason)),
        (Kind::ManifestCapabilities, Outcome::Skipped(reason)),
    ] {
        assert!(snapshot_checks.iter().any(|record| {
            record.target == artifact && record.operation == operation && record.outcome == outcome
        }));
    }
    assert!(
        report
            .gaps()
            .iter()
            .any(|gap| gap.inspection_record().target == artifact)
    );
    assert!(
        observation
            .gaps()
            .iter()
            .any(|gap| gap.inspection_record().target == artifact)
    );
}

fn capture(
    files: impl FnOnce(&mut PackageCapture<'_>, &SkillId) -> Option<PackageFiles<CapturedScript>>,
) -> Observation {
    let mut session = BaselineSession::new(BaselineProfile::Packages, Salt::new([173; 32]));
    let mut package = session.packages().unwrap();
    let id = id(Scope::Project);
    let skills = match files(&mut package, &id) {
        Some(files) => {
            package.record(id.clone(), files);
            vec![session.inspect_skill(id, "example".into(), Ok(MANIFEST), RESOURCES)]
        }
        None => Vec::new(),
    };
    let inventory = build_inventory(
        Vec::new(),
        ProjectScope::Selected,
        vec![location(Scope::Project, skills)],
        None,
    );
    session.finish(inventory, Vec::new())
}

#[test]
fn repeated_package_registration_has_incomplete_coverage_in_either_order() {
    let scope = ScopeKey::derive(&[b"duplicate-package"]);
    for (first, last) in [
        (
            PackageFiles::Skipped(InputIssue::Unreadable),
            PackageFiles::Absent,
        ),
        (
            PackageFiles::Absent,
            PackageFiles::Skipped(InputIssue::Unreadable),
        ),
    ] {
        let observation = capture(|package, skill| {
            package.record(skill.clone(), first);
            Some(last)
        });
        assert!(observation.inspection_records().any(|record| {
            record.target == Target::ScriptDirectory(&id(Scope::Project))
                && record.operation == Kind::ScriptDirectory
                && record.outcome == Outcome::Skipped(Reason::Input(InputIssue::AmbiguousIdentity))
        }));
        assert!(matches!(
            Baseline::new(scope, 0, observation),
            Err(BaselineError::Partial)
        ));
    }
}

#[test]
fn package_comparison_requires_a_completed_directory_check_to_confirm_removal() {
    let initial = capture(|package, skill| {
        let artifact = ArtifactIdRef::script(skill, "scripts/network.sh").unwrap();
        Some(PackageFiles::Listed(vec![package.inspect_script(
            artifact,
            Language::Shell,
            NETWORK,
        )]))
    });
    let baseline = Baseline::new(ScopeKey::derive(&[b"synthetic-coverage"]), 0, initial).unwrap();
    for (after, expected, outcome) in [
        (
            capture(|_, _| None),
            Change::Unknown,
            Outcome::Skipped(Reason::ManifestUnavailable),
        ),
        (
            capture(|_, _| {
                Some(PackageFiles::Listed(vec![CapturedScript::unverified(
                    Script::unavailable_name(),
                )]))
            }),
            Change::Unknown,
            Outcome::Partial(Reason::Script(Problem::UnavailableName)),
        ),
        (
            capture(|_, _| Some(PackageFiles::Absent)),
            Change::Removed,
            Outcome::Completed,
        ),
    ] {
        let changes = baseline.compare(&after).unwrap();
        let package = &changes.packages().unwrap().skills()[0];
        assert_eq!(package.scripts[0].content, Some(expected));
        assert_eq!(package.capabilities[0].source, CapabilitySource::Code);
        assert_eq!(package.capabilities[0].change, expected);
        if outcome.is_completed() {
            assert!(after.inspection_records().any(|record| {
                record.operation == Kind::ScriptDirectory && record.outcome == outcome
            }));
        } else {
            assert!(changes.inspection_exceptions().any(|record| {
                record.operation == Kind::ScriptDirectory && record.outcome == outcome
            }));
        }
        assert_eq!(changes.partial(), outcome.is_incomplete());
    }
}
