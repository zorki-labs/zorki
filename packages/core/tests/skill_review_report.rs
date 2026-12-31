use std::collections::BTreeMap;

use zorki_core::coverage::{BodyCoverage, Coverage, SkipReason};
use zorki_core::coverage::{CodeCoverage, Problem};
use zorki_core::coverage::{InspectionKind, InspectionOutcome, InspectionReason};
use zorki_core::evidence::Capability;
use zorki_core::evidence::{CodeLocation, CodeMatch, Language, Lines, TextEvidence};
use zorki_core::inventory::{
    ArtifactIdRef, InputIssue, MetadataIssue, ProjectScope, Resources, Scope, SkillId,
    SkillLocation, SourceId, SourceKind, build_inventory,
};
use zorki_core::skill_package::{
    OutsideCode, OutsideKind, PackageFiles, Script, ScriptOutcome, UNAVAILABLE_SCRIPT_LABEL,
    inspect,
};
use zorki_core::skill_review::{
    AnalysisOptions, CapabilityCounts, CapabilityMode, Inspection, ReviewBuilder,
};

const HEADER: &[u8] = b"---\nname: fixture\ndescription: Check reports.\n---\n";
const DIRECT: &[u8] = b"Download the documentation from the public website.\n";
const EXAMPLE: &[u8] = b"```sh\ncurl docs.invalid/reference\n```\n";
const SCRIPT: &[u8] = b"# fixture\ncurl docs.invalid/reference\ncurl docs.invalid/another\n";
const NETWORK: Capability = Capability::NetworkAccess;
const RESOURCES: Resources = Resources {
    scripts: Err(InputIssue::NotChecked),
    references: Err(InputIssue::NotChecked),
    assets: Err(InputIssue::NotChecked),
};

fn selected(manifest: &[u8], files: PackageFiles) -> Inspection {
    selected_with_options(AnalysisOptions::default(), manifest, files)
}

fn selected_with_options(
    options: AnalysisOptions,
    manifest: &[u8],
    files: PackageFiles,
) -> Inspection {
    inspected(options, manifest, files, OutsideCode::default())
}

fn inspected(
    options: AnalysisOptions,
    manifest: &[u8],
    files: PackageFiles,
    outside: OutsideCode,
) -> Inspection {
    let mut review = ReviewBuilder::new(options);
    let skill = review.inspect_skill(
        SkillId {
            source: SourceId::SELECTED_PACKAGE,
            relative_path: "SKILL.md".parse().unwrap(),
        },
        "Unnamed Skill".into(),
        Ok(manifest),
        RESOURCES,
    );
    review.finish_selected(skill, files, outside)
}

fn script(path: &str, data: &[u8]) -> Script {
    Script {
        path: path.into(),
        outcome: ScriptOutcome::Inspected(inspect(Language::Shell, data).unwrap()),
    }
}

fn line(first: usize) -> Lines {
    Lines {
        first,
        additional: 0,
    }
}

#[test]
fn skipped_manifest_capabilities_keep_code_evidence() {
    let inspection = selected_with_options(
        AnalysisOptions {
            manifest_capabilities: CapabilityMode::Skip,
        },
        &[HEADER, DIRECT].concat(),
        PackageFiles::Listed(vec![script("scripts/fetch.sh", SCRIPT)]),
    );
    let package = inspection.package();
    assert!(!inspection.review().manifest_capabilities_enabled());
    assert_eq!(inspection.review().body_coverage(), BodyCoverage::Reviewed);
    assert_eq!(package.body_status(), Ok(()));
    let unknown = TextEvidence::Unknown(SkipReason::ManifestCapabilitiesNotChecked);
    assert_eq!(package.sources(NETWORK).text, unknown);
    assert_eq!(package.sources(Capability::ProgramExecution).text, unknown);
    assert_eq!(package.sources(NETWORK).code_match(), CodeMatch::Observed);
    assert_eq!(package.code_coverage(), CodeCoverage::Complete);
    assert_eq!(inspection.review().coverage(), Coverage::Partial);
    let [gap] = inspection.review().gaps() else {
        panic!("expected a manifest capability coverage gap");
    };
    assert_eq!(gap.reason, SkipReason::ManifestCapabilitiesNotChecked);
    assert_eq!(gap.relative_path(), Some("SKILL.md"));
    let capability_checks: Vec<_> = inspection
        .review()
        .inspection_records()
        .filter(|record| record.operation == InspectionKind::ManifestCapabilities)
        .collect();
    assert_eq!(capability_checks, [gap.inspection_record()]);
    assert_eq!(
        capability_checks[0].outcome,
        InspectionOutcome::Skipped(InspectionReason::Body(
            SkipReason::ManifestCapabilitiesNotChecked
        )),
    );
}

#[test]
fn a_review_can_observe_both_manifest_and_script_capabilities() {
    let inspection = selected(
        &[HEADER, DIRECT].concat(),
        PackageFiles::Listed(vec![script("scripts/fetch.sh", SCRIPT)]),
    );
    assert!(inspection.review().manifest_capabilities_enabled());
    assert_eq!(inspection.review().coverage(), Coverage::Complete);
    let network = inspection.package().sources(NETWORK);
    assert_eq!(network.text, TextEvidence::Direct(line(5)));
    assert_eq!(network.code_match(), CodeMatch::Observed);
}

#[test]
fn text_comparison_preserves_all_states_and_physical_lines() {
    for (body, expected) in [
        (
            b"\xffSYNTHETIC_OMITTED".as_slice(),
            TextEvidence::Unknown(SkipReason::InvalidUtf8),
        ),
        (b"Format the report.".as_slice(), TextEvidence::Absent),
        (EXAMPLE, TextEvidence::ExampleOnly(line(6))),
        (DIRECT, TextEvidence::Direct(line(5))),
        (
            &[DIRECT, EXAMPLE].concat(),
            TextEvidence::DirectAndExample {
                instruction: line(5),
                example: line(7),
            },
        ),
    ] {
        let result = selected(
            &[HEADER, body].concat(),
            PackageFiles::Listed(vec![script("scripts/fetch.sh", SCRIPT)]),
        );
        let package = result.package();
        let evidence = package.sources(NETWORK);
        assert_eq!(evidence.text, expected);
        assert_eq!(evidence.code_match(), CodeMatch::Observed);
        assert_eq!(evidence.code_coverage, CodeCoverage::Complete);
        assert_eq!(
            evidence.code_locations().collect::<Vec<_>>(),
            [CodeLocation {
                path: "scripts/fetch.sh",
                lines: Lines {
                    first: 2,
                    additional: 1
                },
            }]
        );
        let unknown = matches!(expected, TextEvidence::Unknown(_));
        assert_eq!(
            result.review().coverage(),
            if unknown {
                Coverage::Partial
            } else {
                Coverage::Complete
            }
        );
        assert!(!format!("{result:?}").contains("SYNTHETIC_OMITTED"));
    }
}

#[test]
fn script_scope_and_code_availability_are_independent() {
    let unread = |name: &str| Script {
        path: format!("scripts/{name}"),
        outcome: ScriptOutcome::without_analyzer(name),
    };
    let nested = || Script {
        path: "scripts/nested".into(),
        outcome: ScriptOutcome::Nested,
    };
    let neutral = || script("scripts/neutral.sh", b"printf 'report'\n");
    for (files, coverage, matching, counts) in [
        (
            PackageFiles::Absent,
            CodeCoverage::NoSupportedScripts,
            CodeMatch::NoSupportedScripts,
            [0, 0, 0, 0, 0, 0, 1, 0, 0],
        ),
        (
            PackageFiles::Listed(vec![]),
            CodeCoverage::NoSupportedScripts,
            CodeMatch::NoSupportedScripts,
            [0, 0, 0, 0, 0, 0, 0, 1, 0],
        ),
        (
            PackageFiles::Listed(vec![unread("notes.txt")]),
            CodeCoverage::NoSupportedScripts,
            CodeMatch::NoSupportedScripts,
            [0, 0, 0, 1, 0, 0, 0, 0, 0],
        ),
        (
            PackageFiles::Listed(vec![unread("notes.txt"), neutral()]),
            CodeCoverage::Complete,
            CodeMatch::Absent,
            [1, 0, 0, 1, 0, 0, 0, 0, 0],
        ),
        (
            PackageFiles::Listed(vec![nested()]),
            CodeCoverage::Limited,
            CodeMatch::Unknown,
            [0, 0, 0, 0, 0, 1, 0, 0, 0],
        ),
        (
            PackageFiles::Listed(vec![unread("run.js")]),
            CodeCoverage::Limited,
            CodeMatch::Unknown,
            [0, 0, 0, 0, 1, 0, 0, 0, 0],
        ),
        (
            PackageFiles::Listed(vec![neutral(), unread("run.js")]),
            CodeCoverage::Limited,
            CodeMatch::Unknown,
            [1, 0, 0, 0, 1, 0, 0, 0, 0],
        ),
        (
            PackageFiles::Listed(vec![script("scripts/network.sh", SCRIPT), unread("run.js")]),
            CodeCoverage::Limited,
            CodeMatch::Observed,
            [1, 0, 0, 0, 1, 0, 0, 0, 0],
        ),
        (
            PackageFiles::Listed(vec![
                unread("run.js"),
                Script {
                    path: "scripts/lost.sh".into(),
                    outcome: ScriptOutcome::Skipped(Problem::Input(InputIssue::Unreadable)),
                },
            ]),
            CodeCoverage::Partial,
            CodeMatch::Unknown,
            [0, 0, 1, 0, 1, 0, 0, 0, 0],
        ),
        (
            PackageFiles::ManifestUnavailable,
            CodeCoverage::Partial,
            CodeMatch::Unknown,
            [0, 0, 0, 0, 0, 0, 0, 0, 1],
        ),
        (
            PackageFiles::Skipped(InputIssue::Unreadable),
            CodeCoverage::Partial,
            CodeMatch::Unknown,
            [0, 0, 0, 0, 0, 0, 0, 0, 1],
        ),
        (
            PackageFiles::Listed(vec![Script {
                path: "scripts/lost.sh".into(),
                outcome: ScriptOutcome::Skipped(Problem::Input(InputIssue::Unreadable)),
            }]),
            CodeCoverage::Partial,
            CodeMatch::Unknown,
            [0, 0, 1, 0, 0, 0, 0, 0, 0],
        ),
        (
            PackageFiles::Listed(vec![script("scripts/neutral.sh", b"printf 'report'\n")]),
            CodeCoverage::Complete,
            CodeMatch::Absent,
            [1, 0, 0, 0, 0, 0, 0, 0, 0],
        ),
        (
            PackageFiles::Listed(vec![script(
                "scripts/partial.sh",
                &[SCRIPT, b"printf 'SYNTHETIC_INPUT\n"].concat(),
            )]),
            CodeCoverage::Partial,
            CodeMatch::Observed,
            [1, 1, 0, 0, 0, 0, 0, 0, 0],
        ),
    ] {
        let result = selected(HEADER, files);
        let source = result.package().sources(NETWORK);
        assert_eq!(source.code_coverage, coverage);
        assert_eq!(source.code_match(), matching);
        assert_eq!(
            result.review().coverage(),
            match coverage {
                CodeCoverage::Limited => Coverage::Limited,
                CodeCoverage::Partial => Coverage::Partial,
                CodeCoverage::Complete | CodeCoverage::NoSupportedScripts => Coverage::Complete,
            }
        );
        let summary = result.summary();
        assert_eq!(
            [
                summary.inspected,
                summary.incomplete,
                summary.skipped,
                summary.unsupported,
                summary.unanalyzed,
                summary.nested,
                summary.absent,
                summary.empty,
                summary.unavailable,
            ],
            counts
        );
        assert_eq!(
            summary.observed_pairs(),
            usize::from(matching == CodeMatch::Observed)
        );
        if matching == CodeMatch::Observed {
            assert_eq!(
                source.code_locations().next().unwrap().lines,
                Lines {
                    first: 2,
                    additional: 1
                }
            );
        }
    }
}

#[test]
fn ambiguous_candidates_are_reported_without_counting_as_observations() {
    let candidate = || {
        script(
            "scripts/a.sh",
            b"test -x fetch || curl() { true; }\ncurl 'https://example.invalid/report'\n",
        )
    };
    let partial = || script("scripts/b.sh", b"printf 'unfinished\n");
    let locations = |inspection: &Inspection| -> Vec<(String, usize)> {
        let network = inspection.package().sources(NETWORK);
        network
            .code_locations()
            .map(|location| (location.path.to_owned(), location.lines.first))
            .collect()
    };
    for (files, coverage) in [
        (vec![candidate()], CodeCoverage::Complete),
        (vec![candidate(), partial()], CodeCoverage::Partial),
    ] {
        let result = selected(HEADER, PackageFiles::Listed(files));
        let network = result.package().sources(NETWORK);
        assert_eq!(network.code_match(), CodeMatch::Ambiguous);
        assert_eq!(network.code_coverage, coverage);
        assert!(!network.is_observed());
        assert_eq!(locations(&result), [("scripts/a.sh".into(), 2)]);
        assert_eq!(network.code_observations().len(), 1);
        assert_eq!(result.package().matched_capabilities().len(), 1);
        assert_eq!(result.summary().observed_pairs(), 0);
        assert_eq!(result.summary().ambiguous_pairs(), 1);
    }

    // A direct instruction is an observation even if the code match is ambiguous.
    let result = selected(
        &[HEADER, DIRECT].concat(),
        PackageFiles::Listed(vec![candidate()]),
    );
    let network = result.package().sources(NETWORK);
    assert_eq!(network.code_match(), CodeMatch::Ambiguous);
    assert!(network.is_observed());

    let result = selected(
        HEADER,
        PackageFiles::Listed(vec![candidate(), script("scripts/fetch.sh", SCRIPT)]),
    );
    assert_eq!(
        result.package().sources(NETWORK).code_match(),
        CodeMatch::Observed
    );
    assert_eq!(locations(&result), [("scripts/fetch.sh".into(), 2)]);
    assert_eq!(result.summary().observed_pairs(), 1);
    assert_eq!(result.summary().ambiguous_pairs(), 0);
}

#[test]
fn unread_entries_are_possible_code_unless_the_name_identifies_a_resource() {
    for name in [
        "run.js",
        "run.TS",
        "run.PY",
        "run.rb",
        "tool.exe",
        "notebook.ipynb",
        ".hidden.js",
        "run",
        "archive.tar.js",
    ] {
        assert_eq!(
            ScriptOutcome::without_analyzer(name),
            ScriptOutcome::UnanalyzedCode,
            "{name}"
        );
    }
    for name in [
        "notes.txt",
        "README.md",
        "logo.svg",
        "data.json",
        "schema.xsd",
        ".gitignore",
        "requirements.txt",
    ] {
        assert_eq!(
            ScriptOutcome::without_analyzer(name),
            ScriptOutcome::Unsupported,
            "{name}"
        );
    }
}

#[test]
fn same_name_skills_keep_file_evidence_and_counts_separate() {
    let mut builder = ReviewBuilder::default();
    let mut locations = Vec::new();
    let mut files = BTreeMap::new();
    for (scope, body, scripts) in [
        (
            Scope::User,
            [DIRECT, EXAMPLE].concat(),
            vec![
                script("scripts/one.sh", SCRIPT),
                script("scripts/two.sh", SCRIPT),
            ],
        ),
        (
            Scope::Project,
            EXAMPLE.to_vec(),
            vec![script("scripts/one.sh", b"printf 'report'\n")],
        ),
    ] {
        let source = SourceId::fixed(scope, SourceKind::Shared);
        let id = SkillId {
            source: source.clone(),
            relative_path: "fixture/SKILL.md".parse().unwrap(),
        };
        let skill = builder.inspect_skill(
            id.clone(),
            "fixture".into(),
            Ok(&[HEADER, &body].concat()),
            RESOURCES,
        );
        assert_eq!(skill.name(), "fixture");
        locations.push(SkillLocation {
            source,
            label: "synthetic".into(),
            status: Ok(()),
            notices: Vec::new(),
            skills: vec![skill],
        });
        files.insert(id, PackageFiles::Listed(scripts));
    }
    let inventory = build_inventory(Vec::new(), ProjectScope::Selected, locations, None);
    let review = builder.finish(&inventory, Vec::new(), Some(files));
    assert_eq!(
        review.capability_counts().next(),
        Some((
            NETWORK,
            CapabilityCounts {
                skills: 2,
                instructions: 1,
                examples: 2,
            }
        ))
    );
    let packages = review.packages().unwrap();
    assert_eq!(packages.summary().code_skills().next(), Some((NETWORK, 1)));
    assert_eq!(packages.summary().inspected, 3);
    assert_eq!(packages.summary().observed_pairs(), 1);
    let [user, project] = packages.packages() else {
        panic!("expected two Skills")
    };
    assert_eq!(user.skill().source.scope, Scope::User);
    assert_eq!(
        user.sources(NETWORK)
            .code_locations()
            .map(|location| location.path)
            .collect::<Vec<_>>(),
        ["scripts/one.sh", "scripts/two.sh"]
    );
    assert_eq!(project.skill().source.scope, Scope::Project);
    assert_eq!(
        project.sources(NETWORK).text,
        TextEvidence::ExampleOnly(line(6))
    );
    assert_eq!(project.sources(NETWORK).code_match(), CodeMatch::Absent);

    let user_sources = user.sources(NETWORK);
    let user_artifact = user_sources
        .code_observations()
        .next()
        .unwrap()
        .artifact
        .unwrap();
    let project_artifact = project.script_entries().next().unwrap().artifact().unwrap();
    assert_eq!(
        user_artifact.relative_path(),
        project_artifact.relative_path()
    );
    assert_eq!(user_artifact.skill(), user.skill());
    assert_eq!(project_artifact.skill(), project.skill());
    assert_ne!(user_artifact, project_artifact);
}

#[test]
fn line_changes_preserve_artifact_identity_and_path_changes_replace_it() {
    let run = |path, data| selected(HEADER, PackageFiles::Listed(vec![script(path, data)]));
    let original = run("scripts/format.sh", SCRIPT);
    let shifted_script = [b"# added\n", SCRIPT].concat();
    let shifted = run("scripts/format.sh", &shifted_script);
    let moved = run("scripts/verify.sh", SCRIPT);
    let observations = [&original, &shifted, &moved].map(|inspection| {
        inspection
            .package()
            .sources(NETWORK)
            .code_observations()
            .next()
            .unwrap()
    });
    let [original_code, shifted_code, moved_code] = observations;
    let artifact = original_code.artifact.unwrap();

    assert_eq!(artifact, shifted_code.artifact.unwrap());
    assert_ne!(artifact, moved_code.artifact.unwrap());
    assert_ne!(original_code.lines.first, shifted_code.lines.first);
    assert_eq!(artifact.into_owned().as_borrowed(), artifact);
    assert_eq!(original_code.capability, NETWORK);
    assert_eq!(
        original
            .package()
            .script_entries()
            .next()
            .unwrap()
            .artifact(),
        Some(artifact)
    );
    assert_eq!(original.package().manifest_id().relative_path(), "SKILL.md");
}

#[test]
fn artifact_keys_require_an_unambiguous_relative_file_entry() {
    let inspection = selected(
        HEADER,
        PackageFiles::Listed(vec![
            Script::unavailable_name(),
            Script {
                path: UNAVAILABLE_SCRIPT_LABEL.into(),
                outcome: ScriptOutcome::Unsupported,
            },
            Script {
                path: "scripts/nested".into(),
                outcome: ScriptOutcome::Nested,
            },
            script("scripts/control\n.sh", SCRIPT),
        ]),
    );
    let package = inspection.package();
    let skill = &package.skill();
    for label in [
        "/tmp/script.sh",
        "scripts/",
        "scripts/.",
        "scripts/..",
        "scripts/../script.sh",
        "scripts/nested/script.sh",
        "scripts/C:script.sh",
        "scripts/back\\slash.sh",
        "scripts/null\0.sh",
    ] {
        assert_eq!(ArtifactIdRef::script(skill, label), None);
    }

    let [unnamed, literal, nested, named] = package
        .script_entries()
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    assert_eq!(unnamed.artifact(), None);
    assert_eq!(unnamed.script().relative_path(), None);
    assert_eq!(unnamed.script().display_label(), UNAVAILABLE_SCRIPT_LABEL);
    assert_eq!(
        literal.artifact().unwrap().relative_path(),
        UNAVAILABLE_SCRIPT_LABEL
    );
    assert_eq!(nested.artifact(), None);
    assert_eq!(
        named.artifact().unwrap().relative_path(),
        "scripts/control\n.sh"
    );

    let shared = SkillId {
        source: SourceId::fixed(Scope::Project, SourceKind::Shared),
        relative_path: "fixture/SKILL.md".parse().unwrap(),
    };
    let other_source = SkillId {
        source: SourceId::fixed(shared.source.scope, SourceKind::Cursor),
        relative_path: shared.relative_path.clone(),
    };
    let other_install = SkillId {
        source: shared.source.clone(),
        relative_path: "moved/SKILL.md".parse().unwrap(),
    };
    let original = ArtifactIdRef::script(&shared, "scripts/format.sh").unwrap();
    assert_ne!(
        original,
        ArtifactIdRef::script(&other_source, "scripts/format.sh").unwrap()
    );
    assert_ne!(
        original,
        ArtifactIdRef::script(&other_install, "scripts/format.sh").unwrap()
    );
}

#[test]
fn empty_scope_and_selected_metadata_are_reported_separately() {
    let inventory = build_inventory(Vec::new(), ProjectScope::Selected, Vec::new(), None);
    let ordinary = ReviewBuilder::default().finish(&inventory, Vec::new(), None);
    let requested = ReviewBuilder::default().finish(&inventory, Vec::new(), Some(BTreeMap::new()));
    assert!(ordinary.packages().is_none());
    assert!(ordinary.manifest_capabilities_enabled());
    assert!(requested.packages().unwrap().packages().is_empty());
    assert_eq!(requested.body_coverage(), BodyCoverage::Empty);
    assert_eq!(requested.coverage(), Coverage::Complete);

    let warning = selected(b"Format the report.", PackageFiles::Absent);
    assert!(
        warning
            .metadata()
            .contains(&MetadataIssue::MissingFrontmatter)
    );
    assert_eq!(warning.review().body_coverage(), BodyCoverage::Reviewed);
    assert_eq!(warning.review().coverage(), Coverage::Complete);
}

#[test]
fn names_outside_scripts_limit_code_coverage_and_keep_absence_unknown() {
    let complete = || PackageFiles::Listed(vec![script("scripts/quiet.sh", b"printf ok\n")]);
    for (files, names, issue, code, coverage) in [
        (
            complete(),
            &["assets/logo.png", "references/guide.md", "LICENSE"][..],
            None,
            CodeCoverage::Complete,
            Coverage::Complete,
        ),
        (
            complete(),
            &["src/index.ts", "run.py"],
            None,
            CodeCoverage::Limited,
            Coverage::Limited,
        ),
        (
            PackageFiles::Absent,
            &["hooks/install.sh"],
            None,
            CodeCoverage::Limited,
            Coverage::Limited,
        ),
        (
            complete(),
            &["run.py"],
            Some(InputIssue::EntryLimit),
            CodeCoverage::Partial,
            Coverage::Partial,
        ),
        (
            PackageFiles::Skipped(InputIssue::Link),
            &["run.py"],
            None,
            CodeCoverage::Partial,
            Coverage::Partial,
        ),
    ] {
        let mut outside = OutsideCode::default();
        for name in names {
            outside.observe(name, OutsideKind::File);
        }
        if let Some(issue) = issue {
            outside.interrupt(issue);
        }
        let inspection = inspected(AnalysisOptions::default(), DIRECT, files, outside);
        let package = inspection.package();
        assert_eq!(package.code_coverage(), code, "{names:?}");
        assert_eq!(inspection.review().coverage(), coverage, "{names:?}");
        let expected = if code == CodeCoverage::Complete {
            CodeMatch::Absent
        } else {
            CodeMatch::Unknown
        };
        assert_eq!(package.sources(NETWORK).code_match(), expected, "{names:?}");
    }
}

#[test]
fn outside_names_are_ordered_and_exclude_other_checks() {
    let mut outside = OutsideCode::default();
    for (path, kind) in [
        ("src/index.ts", OutsideKind::File),
        ("docs", OutsideKind::Link),
        ("run.py", OutsideKind::File),
        ("run.py", OutsideKind::File),
        ("node_modules", OutsideKind::Directory),
        ("SKILL.md", OutsideKind::Link),
        ("scripts", OutsideKind::Link),
        ("scripts/run.js", OutsideKind::File),
        ("notes.txt", OutsideKind::File),
    ] {
        outside.observe(path, kind);
    }
    assert_eq!(outside.issue(), None);
    let inspection = inspected(
        AnalysisOptions::default(),
        DIRECT,
        PackageFiles::Absent,
        outside,
    );
    let entries: Vec<_> = inspection
        .package()
        .outside()
        .unwrap()
        .entries()
        .iter()
        .map(|entry| (entry.relative_path(), entry.kind()))
        .collect();
    assert_eq!(
        entries,
        [
            ("docs", OutsideKind::Link),
            ("node_modules", OutsideKind::Directory),
            ("run.py", OutsideKind::File),
            ("src/index.ts", OutsideKind::File),
        ]
    );
    assert_eq!(inspection.summary().outside, 4);

    let mut invalid = OutsideCode::default();
    invalid.observe("../PRIVATE_PATH.py", OutsideKind::File);
    assert!(invalid.entries().is_empty());
    assert_eq!(invalid.issue(), Some(InputIssue::UnsafeEntry));
}

#[test]
fn listed_paths_stay_within_their_total_size_limit() {
    const LIMIT: usize = 1024 * 1024;
    let total = |outside: &OutsideCode| -> usize {
        let entries = outside.entries().iter();
        entries.map(|entry| entry.relative_path().len()).sum()
    };
    let listing = |count: usize, length: usize| {
        let mut outside = OutsideCode::default();
        for index in 0..count {
            let name = format!("{index:04}{}.py", "a".repeat(length - 7));
            outside.observe(&name, OutsideKind::File);
        }
        outside
    };
    let mut long = listing(4096, 2200);
    // A shorter name cannot reopen a listing that reached the limit.
    long.observe("z.py", OutsideKind::File);
    assert_eq!(long.entries().len(), LIMIT / 2200);
    assert_eq!(long.issue(), Some(InputIssue::PathLimit));

    let exact = listing(1024, 1024);
    assert_eq!((total(&exact), exact.issue()), (LIMIT, None));
}
