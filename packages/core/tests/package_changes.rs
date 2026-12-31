use zorki_core::coverage::Problem;
use zorki_core::environment::{
    Baseline, BaselineError, BaselineProfile, BaselineSession, CapabilitySource, CapturedScript,
    Change, Observation, PackageChanges, Salt, ScopeKey, SkillField,
};
use zorki_core::evidence::{Capability, Language, TextEvidence};
use zorki_core::inventory::{
    ArtifactIdRef, InputIssue, ProjectScope, Resources, Scope, SkillId, SkillLocation, SourceId,
    SourceKind, build_inventory,
};
use zorki_core::skill_package::{PackageFiles, Script, ScriptOutcome};

const SALT: [u8; 32] = [173; 32];

const PLAIN: &str = "Format the report locally.\n";
const DIRECT: &str = "Upload the report to an external service.\n";
const EXAMPLE: &str = "```sh\ncurl docs.invalid/reference\n```\n";
const NETWORK: &[u8] =
    b"from urllib.request import urlopen\nurlopen('https://example.invalid/PRIVATE_URL')\n";
const SHIFTED: &[u8] = b"# PRIVATE_COMMENT\nfrom urllib.request import urlopen\nurlopen('https://example.invalid/PRIVATE_URL')\n";
const AMBIGUOUS: &[u8] = b"from urllib.request import urlopen\nif flag:\n    urlopen = helper\nurlopen('https://example.invalid/PRIVATE_URL')\n";
const QUIET: &[u8] = b"print('summary')\n";
const PARTIAL_SHELL: &[u8] = b"curl example.invalid/reference\nprintf 'unfinished\n";

#[derive(Clone, Copy)]
enum File<'a> {
    Bytes(&'a [u8]),
    AnalysisOnly(&'a [u8]),
    ForeignRead(&'a [u8]),
    OversizedRetry,
    FirstOfTwoReads,
    Link,
    Nested,
    Unread,
    Unstable,
}

use File::{
    AnalysisOnly, Bytes, FirstOfTwoReads, ForeignRead, Link, Nested, OversizedRetry, Unread,
    Unstable,
};

struct TestPackage<'a> {
    body: &'a str,
    files: &'a [(&'a str, File<'a>)],
    source: SourceId,
}

fn project(body: &str, files: &[(&str, File<'_>)], lock: Option<&[u8]>) -> Observation {
    observe(
        &[TestPackage {
            body,
            files,
            source: SourceId::fixed(Scope::Project, SourceKind::Shared),
        }],
        lock,
    )
}

fn observe(inputs: &[TestPackage<'_>], lock: Option<&[u8]>) -> Observation {
    let mut session = BaselineSession::new(BaselineProfile::Packages, Salt::new(SALT));
    let locations = inputs
        .iter()
        .map(|input| {
            let id = SkillId {
                source: input.source.clone(),
                relative_path: "formatter/SKILL.md".parse().unwrap(),
            };
            let manifest = format!(
                "---\nname: formatter\ndescription: PRIVATE_DESCRIPTION\n---\n{}",
                input.body
            );
            let skill = session.inspect_skill(
                id.clone(),
                "formatter".into(),
                Ok(manifest.as_bytes()),
                Resources {
                    scripts: Err(InputIssue::NotChecked),
                    references: Err(InputIssue::NotChecked),
                    assets: Err(InputIssue::NotChecked),
                },
            );
            let mut package = session.packages().unwrap();
            let scripts = input
                .files
                .iter()
                .map(|(name, file)| {
                    let path = format!("scripts/{name}");
                    let artifact = ArtifactIdRef::script(&id, &path).unwrap();
                    let outcome = match file {
                        Bytes(bytes) => {
                            return package.inspect_script(
                                artifact,
                                Language::from_filename(name).unwrap(),
                                bytes,
                            );
                        }
                        AnalysisOnly(bytes) => ScriptOutcome::Inspected(
                            zorki_core::skill_package::inspect(
                                Language::from_filename(name).unwrap(),
                                bytes,
                            )
                            .unwrap(),
                        ),
                        ForeignRead(bytes) => {
                            let mut other =
                                BaselineSession::new(BaselineProfile::Packages, Salt::new(SALT));
                            return other.packages().unwrap().inspect_script(
                                artifact,
                                Language::from_filename(name).unwrap(),
                                bytes,
                            );
                        }
                        OversizedRetry => {
                            package.inspect_script(artifact, Language::Python, QUIET);
                            return package.inspect_script(
                                artifact,
                                Language::Python,
                                &vec![b' '; zorki_core::MAX_INPUT_BYTES + 1],
                            );
                        }
                        FirstOfTwoReads => {
                            let first = package.inspect_script(artifact, Language::Python, NETWORK);
                            package.inspect_script(artifact, Language::Python, QUIET);
                            return first;
                        }
                        Link => ScriptOutcome::Skipped(Problem::Input(InputIssue::Link)),
                        Unstable => {
                            ScriptOutcome::Skipped(Problem::Input(InputIssue::UnstableRead))
                        }
                        Nested => ScriptOutcome::Nested,
                        Unread => ScriptOutcome::without_analyzer(name),
                    };
                    CapturedScript::unverified(Script { path, outcome })
                })
                .collect();
            package.record(id, PackageFiles::Listed(scripts));
            SkillLocation {
                source: input.source.clone(),
                label: "/synthetic-private/root".into(),
                status: Ok(()),
                skills: vec![skill],
                notices: Vec::new(),
            }
        })
        .collect();
    let inventory = build_inventory(
        Vec::new(),
        ProjectScope::Selected,
        locations,
        Some(lock.ok_or(InputIssue::Missing)),
    );
    session.finish(inventory, Vec::new())
}

fn scope() -> ScopeKey {
    ScopeKey::derive(&[b"project", b"fixture", b"packages"])
}

fn save(observation: Observation) -> Baseline {
    Baseline::new(scope(), 0, observation).unwrap()
}

fn code_changes(report: &PackageChanges<'_>) -> Vec<(CapabilitySource, Change)> {
    report
        .skills()
        .iter()
        .flat_map(|skill| &skill.capabilities)
        .map(|item| {
            assert_eq!(item.capability, Capability::NetworkAccess);
            (item.source, item.change)
        })
        .collect()
}

#[test]
fn an_operation_that_can_move_to_unread_code_is_not_reported_as_removed() {
    let baseline = save(project(PLAIN, &[("a.py", Bytes(NETWORK))], None));
    for (unread, limited, change) in [
        ("run.js", true, Change::Unknown),
        ("notes.txt", false, Change::Removed),
    ] {
        let current = project(PLAIN, &[("a.py", Bytes(QUIET)), (unread, Unread)], None);
        let report = baseline.compare(&current).unwrap();
        assert!(!report.partial(), "{unread}");
        let packages = report.packages().unwrap();
        assert_eq!(packages.limited(), limited, "{unread}");
        assert_eq!(
            code_changes(packages),
            [(CapabilitySource::Code, change)],
            "{unread}"
        );
        let [skill] = packages.skills() else {
            panic!("expected one Skill");
        };
        // The file itself was read, so its own evidence stays conclusive.
        assert_eq!(skill.scripts[0].capabilities[0].change, Change::Removed);
    }
}

#[test]
fn an_operation_that_can_come_from_unread_baseline_code_is_not_reported_as_new() {
    let current = project(PLAIN, &[("run.py", Bytes(NETWORK))], None);
    for (unread, entry, limited, change) in [
        ("run.js", Unread, true, Change::Unknown),
        (".deploy", Unread, true, Change::Unknown),
        ("lib", Nested, true, Change::Unknown),
        ("notes.txt", Unread, false, Change::Added),
        (".gitignore", Unread, false, Change::Added),
    ] {
        let saved = save(project(PLAIN, &[(unread, entry)], None));
        let bytes = saved.encode().unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains(unread));
        let baseline = Baseline::decode(&bytes, scope(), BaselineProfile::Packages).unwrap();
        let report = baseline.compare(&current).unwrap();
        assert!(!report.partial(), "{unread}");
        let packages = report.packages().unwrap();
        assert_eq!(packages.unread_code(), (limited, false), "{unread}");
        assert_eq!(packages.limited(), limited, "{unread}");
        assert_eq!(
            code_changes(packages),
            [(CapabilitySource::Code, change)],
            "{unread}"
        );
        let [skill] = packages.skills() else {
            panic!("expected one Skill");
        };
        // The new file is a separate observation with its own conclusive result.
        assert_eq!(skill.change, Change::Modified);
        assert_eq!(skill.scripts[0].content, Some(Change::Added));
        assert_eq!(skill.scripts[0].capabilities[0].change, Change::Added);
    }
}

#[test]
fn ambiguous_evidence_never_confirms_an_added_or_removed_capability() {
    for (before, after, change) in [
        (NETWORK, AMBIGUOUS, Some(Change::Unknown)),
        (AMBIGUOUS, NETWORK, Some(Change::Unknown)),
        (QUIET, AMBIGUOUS, Some(Change::Unknown)),
        (AMBIGUOUS, QUIET, None),
    ] {
        let saved = save(project(PLAIN, &[("a.py", Bytes(before))], None));
        let bytes = saved.encode().unwrap();
        let baseline = Baseline::decode(&bytes, scope(), BaselineProfile::Packages).unwrap();
        let current = project(PLAIN, &[("a.py", Bytes(after))], None);
        let report = baseline.compare(&current).unwrap();
        assert!(!report.partial());
        let packages = report.packages().unwrap();
        let expected: Vec<_> = change
            .map(|change| (CapabilitySource::Code, change))
            .into_iter()
            .collect();
        assert_eq!(code_changes(packages), expected);
        let [skill] = packages.skills() else {
            panic!("expected one Skill");
        };
        assert_eq!(skill.change, Change::Modified);
        let [script] = skill.scripts.as_slice() else {
            panic!("expected one script");
        };
        assert_eq!(script.capabilities.first().map(|item| item.change), change);
        assert_eq!(script.ambiguous.len(), usize::from(after == AMBIGUOUS));
    }

    let baseline = save(project(PLAIN, &[("a.py", Bytes(AMBIGUOUS))], None));
    let unchanged = project(PLAIN, &[("a.py", Bytes(AMBIGUOUS))], None);
    let report = baseline.compare(&unchanged).unwrap();
    assert!(report.packages().unwrap().skills().is_empty());

    let mut json: serde_json::Value = serde_json::from_slice(&baseline.encode().unwrap()).unwrap();
    let script = &mut json["packages"]["skills"][0]["scripts"][0];
    assert_eq!(script["ambiguous"], serde_json::json!(["CAP-001"]));
    script["code"] = serde_json::json!(["CAP-001"]);
    assert!(matches!(
        Baseline::decode(
            &serde_json::to_vec(&json).unwrap(),
            scope(),
            BaselineProfile::Packages,
        ),
        Err(BaselineError::Invalid)
    ));
}

#[test]
fn baselines_without_the_unread_code_state_need_a_new_capture() {
    let bytes = save(project(PLAIN, &[("a.py", Bytes(QUIET))], None))
        .encode()
        .unwrap();
    let decode = |json: &serde_json::Value| {
        Baseline::decode(
            &serde_json::to_vec(json).unwrap(),
            scope(),
            BaselineProfile::Packages,
        )
    };
    let mut json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let package = json["packages"]["skills"][0].as_object_mut().unwrap();
    package.remove("unread_code").unwrap();
    assert!(matches!(decode(&json), Err(BaselineError::Invalid)));
    for earlier in [2, 3] {
        json["schema"] = earlier.into();
        assert!(matches!(decode(&json), Err(BaselineError::Version)));
    }
}

#[test]
fn recording_the_first_read_preserves_its_fingerprint_and_capabilities() {
    let baseline = save(project(PLAIN, &[("a.py", FirstOfTwoReads)], None));
    let reread_first = project(PLAIN, &[("a.py", Bytes(NETWORK))], None);
    let report = baseline.compare(&reread_first).unwrap();
    assert!(report.packages().unwrap().skills().is_empty());

    let reread_second = project(PLAIN, &[("a.py", Bytes(QUIET))], None);
    let changes = baseline.compare(&reread_second).unwrap();
    let report = changes.packages().unwrap();
    assert_eq!(
        report.skills()[0].scripts[0].content,
        Some(Change::Modified)
    );
    assert_eq!(
        code_changes(report),
        [(CapabilitySource::Code, Change::Removed)]
    );
}

#[test]
fn file_bytes_bindings_and_skill_capabilities_compare_independently() {
    use CapabilitySource::{Code, Example, Instruction};
    use Change::{Added, Modified, Removed, Unknown};

    struct Case<'a> {
        name: &'a str,
        before: &'a [(&'a str, File<'a>)],
        after: &'a [(&'a str, File<'a>)],
        bodies: (&'a str, &'a str),
        files: &'a [Change],
        capabilities: &'a [(CapabilitySource, Change)],
        partial: bool,
    }

    for case in [
        Case {
            name: "line shift",
            before: &[("a.py", Bytes(NETWORK))],
            after: &[("a.py", Bytes(SHIFTED))],
            bodies: (PLAIN, PLAIN),
            files: &[Modified],
            capabilities: &[],
            partial: false,
        },
        Case {
            name: "second binding",
            before: &[("a.py", Bytes(NETWORK))],
            after: &[("a.py", Bytes(NETWORK)), ("b.py", Bytes(NETWORK))],
            bodies: (PLAIN, PLAIN),
            files: &[Added],
            capabilities: &[],
            partial: false,
        },
        Case {
            name: "move capability",
            before: &[("a.py", Bytes(NETWORK)), ("b.py", Bytes(QUIET))],
            after: &[("a.py", Bytes(QUIET)), ("b.py", Bytes(NETWORK))],
            bodies: (PLAIN, PLAIN),
            files: &[Modified, Modified],
            capabilities: &[],
            partial: false,
        },
        Case {
            name: "existing instruction first appears in code",
            before: &[("a.py", Bytes(QUIET))],
            after: &[("a.py", Bytes(NETWORK))],
            bodies: (DIRECT, DIRECT),
            files: &[Modified],
            capabilities: &[(Code, Added)],
            partial: false,
        },
        Case {
            name: "example only",
            before: &[],
            after: &[],
            bodies: (PLAIN, EXAMPLE),
            files: &[],
            capabilities: &[(Example, Added)],
            partial: false,
        },
        Case {
            name: "body and three scripts",
            before: &[
                ("a.py", Bytes(QUIET)),
                ("b.py", Bytes(QUIET)),
                ("c.py", Bytes(QUIET)),
            ],
            after: &[
                ("a.py", Bytes(NETWORK)),
                ("b.py", Bytes(NETWORK)),
                ("c.py", Bytes(NETWORK)),
            ],
            bodies: (PLAIN, DIRECT),
            files: &[Modified, Modified, Modified],
            capabilities: &[(Code, Added), (Instruction, Added)],
            partial: false,
        },
        Case {
            name: "removed under complete coverage",
            before: &[("a.py", Bytes(NETWORK))],
            after: &[],
            bodies: (PLAIN, PLAIN),
            files: &[Removed],
            capabilities: &[(Code, Removed)],
            partial: false,
        },
        Case {
            name: "complete directory listing with an unread script",
            before: &[("a.py", Bytes(NETWORK)), ("b.py", Bytes(QUIET))],
            after: &[("b.py", Link)],
            bodies: (PLAIN, PLAIN),
            files: &[Removed, Unknown],
            capabilities: &[(Code, Unknown)],
            partial: true,
        },
        Case {
            name: "positive code evidence survives a partial parse",
            before: &[],
            after: &[("a.sh", Bytes(PARTIAL_SHELL))],
            bodies: (PLAIN, PLAIN),
            files: &[Added],
            capabilities: &[(Code, Added)],
            partial: true,
        },
        Case {
            name: "link",
            before: &[("a.py", Bytes(NETWORK))],
            after: &[("a.py", Link)],
            bodies: (PLAIN, PLAIN),
            files: &[Unknown],
            capabilities: &[(Code, Unknown)],
            partial: true,
        },
        Case {
            name: "read instability",
            before: &[("a.py", Bytes(NETWORK))],
            after: &[("a.py", Unstable)],
            bodies: (PLAIN, PLAIN),
            files: &[Unknown],
            capabilities: &[(Code, Unknown)],
            partial: true,
        },
        Case {
            name: "analysis without a fingerprint cannot confirm capability loss",
            before: &[("a.py", Bytes(NETWORK))],
            after: &[("a.py", AnalysisOnly(QUIET))],
            bodies: (PLAIN, PLAIN),
            files: &[Unknown],
            capabilities: &[(Code, Unknown)],
            partial: true,
        },
        Case {
            name: "an oversized retry cannot reuse the previous fingerprint",
            before: &[("a.py", Bytes(NETWORK))],
            after: &[("a.py", OversizedRetry)],
            bodies: (PLAIN, PLAIN),
            files: &[Unknown],
            capabilities: &[(Code, Unknown)],
            partial: true,
        },
        Case {
            name: "a different session with the same salt cannot confirm capability loss",
            before: &[("a.py", Bytes(NETWORK))],
            after: &[("a.py", ForeignRead(QUIET))],
            bodies: (PLAIN, PLAIN),
            files: &[Unknown],
            capabilities: &[(Code, Unknown)],
            partial: true,
        },
        Case {
            name: "two observations submitted as one directory entry leave coverage unknown",
            before: &[("a.py", Bytes(NETWORK))],
            after: &[("a.py", Bytes(NETWORK)), ("a.py", Bytes(QUIET))],
            bodies: (PLAIN, PLAIN),
            files: &[Unknown],
            capabilities: &[(Code, Unknown)],
            partial: true,
        },
        Case {
            name: "analysis without a fingerprint cannot confirm a new capability",
            before: &[],
            after: &[("a.py", AnalysisOnly(NETWORK))],
            bodies: (PLAIN, PLAIN),
            files: &[Unknown],
            capabilities: &[],
            partial: true,
        },
        Case {
            name: "outside scope",
            before: &[("a.py", Bytes(NETWORK))],
            after: &[("a.py", Nested)],
            bodies: (PLAIN, PLAIN),
            files: &[Unknown],
            capabilities: &[(Code, Unknown)],
            partial: true,
        },
    ] {
        let baseline = save(project(case.bodies.0, case.before, None));
        let current = project(case.bodies.1, case.after, None);
        let report = baseline.compare(&current).unwrap();
        assert_eq!(report.partial(), case.partial, "{}", case.name);
        let packages = report.packages().unwrap();
        let [skill] = packages.skills() else {
            panic!("{}", case.name);
        };
        assert_eq!(
            skill.body,
            (case.bodies.0 != case.bodies.1).then_some(Modified),
            "{}",
            case.name
        );
        assert_eq!(
            skill
                .scripts
                .iter()
                .filter_map(|file| file.content)
                .collect::<Vec<_>>(),
            case.files,
            "{}",
            case.name
        );
        assert_eq!(code_changes(packages), case.capabilities, "{}", case.name);
        if case.name == "line shift" {
            assert_eq!(skill.scripts[0].evidence[0].lines.first, 3);
            assert!(skill.scripts[0].capabilities.is_empty());
        }
        if case.name == "second binding" {
            assert_eq!(skill.scripts[0].capabilities[0].change, Added);
        }
        if case.name == "existing instruction first appears in code" {
            assert!(matches!(
                skill
                    .current
                    .unwrap()
                    .sources(Capability::NetworkAccess)
                    .text,
                TextEvidence::Direct(_)
            ));
            assert!(report.new_findings().is_empty());
        }
        if case.name == "body and three scripts" {
            assert_eq!(report.count(Modified), 1);
            assert_eq!(report.new_findings()[0].finding.rule, "SKL-002");
        }
    }
}

#[test]
fn analyzer_version_mismatch_leaves_byte_comparison_available() {
    let baseline = save(project(
        PLAIN,
        &[("a.py", Bytes(NETWORK)), ("b.py", Bytes(QUIET))],
        None,
    ));
    let mut encoded: serde_json::Value =
        serde_json::from_slice(&baseline.encode().unwrap()).unwrap();
    encoded["packages"]["script_analyzer"] = "packages-v999".into();
    let old = Baseline::decode(
        &serde_json::to_vec(&encoded).unwrap(),
        scope(),
        BaselineProfile::Packages,
    )
    .unwrap();
    let current = project(
        PLAIN,
        &[("a.py", Bytes(NETWORK)), ("b.py", Bytes(NETWORK))],
        None,
    );
    let report = old.compare(&current).unwrap();
    assert!(report.partial());
    assert!(report.gaps().is_empty());
    let packages = report.packages().unwrap();
    assert!(!packages.code_comparable());
    assert!(packages.manifest_comparable());
    let [script] = packages.skills()[0].scripts.as_slice() else {
        panic!("expected one modified file");
    };
    assert_eq!(script.artifact.relative_path(), "scripts/b.py");
    assert_eq!(script.content, Some(Change::Modified));
    assert!(script.capabilities.is_empty());
    assert!(packages.skills()[0].capabilities.is_empty());
}

#[test]
fn matching_names_and_origin_changes_do_not_mix_code_evidence() {
    let lock = |origin: &str| {
        format!(
            r#"{{"version":2,"skills":{{"formatter":{{"source":"demo/{origin}","sourceType":"github"}}}}}}"#
        )
    };
    let user = SourceId::fixed(Scope::User, SourceKind::Shared);
    let project = SourceId::fixed(Scope::Project, SourceKind::Shared);
    let initial = observe(
        &[
            TestPackage {
                body: PLAIN,
                files: &[("format.py", Bytes(NETWORK))],
                source: user.clone(),
            },
            TestPackage {
                body: PLAIN,
                files: &[("format.py", Bytes(QUIET))],
                source: project.clone(),
            },
        ],
        Some(lock("before").as_bytes()),
    );
    let baseline = save(initial);
    let current = observe(
        &[
            TestPackage {
                body: PLAIN,
                files: &[("format.py", Bytes(NETWORK))],
                source: user.clone(),
            },
            TestPackage {
                body: PLAIN,
                files: &[("format.py", Bytes(NETWORK))],
                source: project.clone(),
            },
        ],
        Some(lock("after").as_bytes()),
    );
    let changes = baseline.compare(&current).unwrap();
    let report = changes.packages().unwrap();
    let [changed] = report.skills() else {
        panic!("expected one changed Skill");
    };
    assert_eq!(changed.skill().unwrap().id.source, project);
    assert_eq!(changed.fields, [SkillField::Origin]);
    assert_eq!(
        code_changes(report),
        [(CapabilitySource::Code, Change::Added)]
    );
    let origin_only = observe(
        &[
            TestPackage {
                body: PLAIN,
                files: &[("format.py", Bytes(NETWORK))],
                source: user.clone(),
            },
            TestPackage {
                body: PLAIN,
                files: &[("format.py", Bytes(QUIET))],
                source: project.clone(),
            },
        ],
        Some(lock("after").as_bytes()),
    );
    let changes = baseline.compare(&origin_only).unwrap();
    let report = changes.packages().unwrap();
    assert_eq!(report.skills()[0].fields, [SkillField::Origin]);
    assert!(report.skills()[0].scripts.is_empty());
    assert!(report.skills()[0].capabilities.is_empty());
}

#[test]
fn stored_package_references_are_validated_and_debug_hides_private_inputs() {
    let baseline = save(project(PLAIN, &[("a.py", Bytes(NETWORK))], None));
    let bytes = baseline.encode().unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let stored = &json["packages"]["skills"][0]["scripts"][0];
    let digest = stored["fingerprint"].to_string();
    let debug = format!("{baseline:?}");
    for private in ["PRIVATE_", "/synthetic-private/", "https://", &digest] {
        assert!(!debug.contains(private));
    }
    assert!(!String::from_utf8_lossy(&bytes).contains("PRIVATE_"));
    assert!(debug.contains("<redacted fingerprint>"));
    assert_eq!(
        Baseline::decode(&bytes, scope(), BaselineProfile::Packages)
            .unwrap()
            .encode()
            .unwrap(),
        bytes
    );
    assert!(matches!(
        Baseline::decode(&bytes, scope(), BaselineProfile::Environment),
        Err(BaselineError::Profile)
    ));
    for (field, invalid) in [
        ("path", "scripts/../hidden.py".into()),
        ("code", serde_json::json!(["CAP-999"])),
        ("fingerprint", serde_json::json!([1, 2, 3])),
    ] {
        let mut bad = json.clone();
        bad["packages"]["skills"][0]["scripts"][0][field] = invalid;
        assert!(
            Baseline::decode(
                &serde_json::to_vec(&bad).unwrap(),
                scope(),
                BaselineProfile::Packages
            )
            .is_err()
        );
    }
    let mut duplicate = json.clone();
    duplicate["packages"]["skills"][0]["scripts"]
        .as_array_mut()
        .unwrap()
        .push(stored.clone());
    assert!(
        Baseline::decode(
            &serde_json::to_vec(&duplicate).unwrap(),
            scope(),
            BaselineProfile::Packages
        )
        .is_err()
    );
    let mut foreign = json;
    foreign["packages"]["skills"][0]["skill"]["relative_path"] = "foreign/SKILL.md".into();
    assert!(
        Baseline::decode(
            &serde_json::to_vec(&foreign).unwrap(),
            scope(),
            BaselineProfile::Packages
        )
        .is_err()
    );
}
