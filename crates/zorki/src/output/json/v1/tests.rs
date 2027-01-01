use std::io;

use serde_json::{Value, json};
use zorki_core::coverage::Problem;
use zorki_core::evidence::Language;
use zorki_core::evidence::{Capability, Evidence};
use zorki_core::inventory::{ArtifactIdRef, InputIssue, Resources, SkillId};
use zorki_core::skill_package::{
    OutsideCode, OutsideKind, PackageFiles, Script, ScriptOutcome, UNAVAILABLE_SCRIPT_LABEL,
    inspect,
};
use zorki_core::skill_review::{AnalysisOptions, CapabilityMode, Inspection, ReviewBuilder};

use super::{MANIFEST, Report, SafePath, render_inspect};

const DIRECT_AND_EXAMPLE: &[u8] = b"---\nname: synthetic-name\ndescription: PRIVATE_DESCRIPTION\n---\nUpload the report to an external service. PRIVATE_BODY\n\n```sh\ncurl docs.invalid/PRIVATE_URL\n```\n";
const SCRIPT: &[u8] =
    b"curl 'https://docs.invalid/PRIVATE_TARGET'\ncurl docs.invalid/PRIVATE_SECOND\n";

fn selected(builder: ReviewBuilder, body: &[u8], files: PackageFiles) -> Inspection {
    selected_with_names(builder, body, files, OutsideCode::default())
}

fn selected_with_names(
    mut builder: ReviewBuilder,
    body: &[u8],
    files: PackageFiles,
    outside: OutsideCode,
) -> Inspection {
    let skill = builder.inspect_skill(
        SkillId::selected_package(),
        "Unnamed Skill".into(),
        Ok(body),
        Resources {
            scripts: Err(InputIssue::NotChecked),
            references: Err(InputIssue::NotChecked),
            assets: Err(InputIssue::NotChecked),
        },
    );
    builder.finish_selected(skill, files, outside)
}

fn script(path: &str, data: &[u8]) -> Script {
    Script {
        path: path.into(),
        outcome: ScriptOutcome::Inspected(inspect(Language::Shell, data).unwrap()),
    }
}

fn document(inspection: &Inspection) -> Value {
    let mut bytes = Vec::new();
    render_inspect(&mut bytes, inspection).unwrap();
    assert_eq!(bytes.iter().filter(|byte| **byte == b'\n').count(), 1);
    assert_eq!(bytes.last(), Some(&b'\n'));
    for excluded in ["PRIVATE_", "synthetic-name", "docs.invalid"] {
        assert!(!String::from_utf8_lossy(&bytes).contains(excluded));
    }
    let report: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(!report.to_string().contains("PRIVATE_"));
    report
}

#[test]
fn projects_findings_and_both_sources_from_one_inspection() {
    let inspection = selected(
        ReviewBuilder::default(),
        DIRECT_AND_EXAMPLE,
        PackageFiles::Listed(vec![
            script("scripts/first.sh", SCRIPT),
            script(
                "scripts/second.sh",
                b"# test fixture\ncurl docs.invalid/private\n",
            ),
        ]),
    );
    let report = document(&inspection);
    let [finding] = inspection.review().findings() else {
        panic!("one finding expected");
    };
    let Evidence::Instruction {
        line,
        additional_lines,
        ..
    } = finding.evidence()
    else {
        panic!("expected an instruction");
    };
    assert_eq!(
        report["findings"],
        json!([{
            "id": finding.rule_id().as_str(),
            "priority": "medium",
            "confidence": "medium",
            "evidence": {"kind": "instruction", "path": MANIFEST, "first_line": line, "additional_lines": additional_lines}
        }])
    );
    let sources = inspection.package().sources(Capability::NetworkAccess);
    let code_locations: Vec<_> = sources
        .code_locations()
        .map(|location| {
            json!({
                "path": location.path,
                "first_line": location.lines.first,
                "additional_lines": location.lines.additional
            })
        })
        .collect();
    assert_eq!(
        report["capabilities"],
        json!([{
            "id": "CAP-001",
            "text": {
                "state": "direct_and_example",
                "instruction": {"path": MANIFEST, "first_line": 5, "additional_lines": 0},
                "example": {"path": MANIFEST, "first_line": 8, "additional_lines": 0}
            },
            "code": {"state": "observed", "locations": code_locations}
        }])
    );
    assert_eq!(
        report["summary"]["scripts_inspected"],
        inspection.summary().inspected
    );
    assert_eq!(report["summary"]["observed_capabilities"], 1);
}

#[test]
fn skipped_manifest_capabilities_remain_unknown_with_code_evidence() {
    let inspection = selected(
        ReviewBuilder::new(AnalysisOptions {
            manifest_capabilities: CapabilityMode::Skip,
        }),
        DIRECT_AND_EXAMPLE,
        PackageFiles::Listed(vec![script("scripts/first.sh", SCRIPT)]),
    );
    let report = document(&inspection);
    assert_eq!(
        report["coverage"],
        json!({
            "status": "partial", "body": "reviewed", "code": "complete",
            "gaps": [{"scope": "manifest", "path": MANIFEST, "reason": "manifest_capabilities_not_checked"}]
        })
    );
    assert_eq!(
        report["capabilities"][0]["text"],
        json!({
            "state": "unknown", "reason": "manifest_capabilities_not_checked"
        })
    );
    assert_eq!(report["capabilities"][0]["code"]["state"], "observed");
}

#[test]
fn distinguishes_example_and_direct_evidence_without_code_matches() {
    let direct = b"Upload the report to an external service.\n";
    let example = b"```sh\ncurl docs.invalid/example\n```\n";
    for (body, files, text, code) in [
        (
            direct.as_slice(),
            PackageFiles::Absent,
            "direct",
            "no_supported_scripts",
        ),
        (
            example.as_slice(),
            PackageFiles::Listed(vec![script("scripts/neutral.sh", b"printf 'example'\n")]),
            "example_only",
            "absent",
        ),
        (
            direct.as_slice(),
            PackageFiles::Skipped(InputIssue::Link),
            "direct",
            "unknown",
        ),
    ] {
        let inspection = selected(ReviewBuilder::default(), body, files);
        let report = document(&inspection);
        let category = &report["capabilities"][0];
        assert_eq!(category["id"], "CAP-001");
        assert_eq!(category["text"]["state"], text);
        assert_eq!(category["code"], json!({ "state": code }));
    }
}

#[test]
fn lists_ambiguous_candidates_without_counting_them() {
    let candidate = || {
        script(
            "scripts/fetch.sh",
            b"test -x fetch || curl() { true; }\ncurl docs.invalid/PRIVATE_URL\nprintf `date`\n",
        )
    };
    let report = document(&selected(
        ReviewBuilder::default(),
        b"Format the report.",
        PackageFiles::Listed(vec![candidate()]),
    ));
    let location = json!({"path": "scripts/fetch.sh", "first_line": 2, "additional_lines": 0});
    assert_eq!(
        report["capabilities"],
        json!([{
            "id": "CAP-001",
            "text": {"state": "absent"},
            "code": {"state": "ambiguous", "locations": [location]}
        }])
    );
    assert_eq!(report["summary"]["observed_capabilities"], 0);
    assert_eq!(
        report["coverage"]["gaps"],
        json!([{"scope": "script", "path": "scripts/fetch.sh", "state": "incomplete", "reason": "unsupported_syntax"}])
    );

    let mixed = document(&selected(
        ReviewBuilder::default(),
        b"Format the report.",
        PackageFiles::Listed(vec![candidate(), script("scripts/get.sh", SCRIPT)]),
    ));
    let code = &mixed["capabilities"][0]["code"];
    assert_eq!(code["state"], "observed");
    assert_eq!(code["locations"].as_array().unwrap().len(), 1);
    assert_eq!(code["locations"][0]["path"], "scripts/get.sh");
    assert_eq!(mixed["summary"]["observed_capabilities"], 1);
}

#[test]
fn separates_directory_gaps_skips_and_incomplete_scripts() {
    let inspection = selected(
        ReviewBuilder::default(),
        b"Format the report.",
        PackageFiles::Skipped(InputIssue::EntryLimit),
    );
    let report = document(&inspection);
    assert_eq!(
        report["coverage"]["gaps"],
        json!([{"scope": "scripts_directory", "reason": "entry_limit"}])
    );
    assert_eq!(report["summary"]["unavailable_inputs"], 1);
    assert_eq!(report["summary"]["findings"], 0);

    let inspection = selected(
        ReviewBuilder::default(),
        b"Format the report.",
        PackageFiles::Listed(vec![
            Script::unavailable_name(),
            Script {
                path: "scripts/missing.sh".into(),
                outcome: ScriptOutcome::Skipped(Problem::Input(InputIssue::Unreadable)),
            },
            script(
                "scripts/partial.sh",
                &[SCRIPT, b"printf 'PRIVATE_PARSER\n"].concat(),
            ),
        ]),
    );
    let report = document(&inspection);
    assert_eq!(report["coverage"]["code"], "partial");
    assert_eq!(
        report["coverage"]["gaps"],
        json!([
            {"scope": "script", "path": null, "path_withheld": true, "state": "skipped", "reason": "unsafe_entry"},
            {"scope": "script", "path": "scripts/missing.sh", "state": "skipped", "reason": "unreadable"},
            {"scope": "script", "path": "scripts/partial.sh", "state": "incomplete", "reason": "malformed_syntax"}
        ])
    );
    assert_eq!(report["summary"]["scripts_inspected"], 1);
    assert_eq!(report["summary"]["scripts_incomplete"], 1);
    assert_eq!(report["summary"]["scripts_skipped"], 2);
    assert_eq!(report["capabilities"][0]["code"]["state"], "observed");
}

#[test]
fn lists_unread_code_separately_from_failed_checks() {
    let unread = |name: &str| Script {
        path: format!("scripts/{name}"),
        outcome: ScriptOutcome::without_analyzer(name),
    };
    let nested = Script {
        path: "scripts/lib".into(),
        outcome: ScriptOutcome::Nested,
    };
    let limited = document(&selected(
        ReviewBuilder::default(),
        b"Upload the report to an external service.",
        PackageFiles::Listed(vec![
            nested,
            unread("notes.txt"),
            unread("run.js"),
            unread("PRIVATE_NAME\n.js"),
        ]),
    ));
    assert_eq!(
        limited["coverage"],
        json!({
            "status": "limited", "body": "reviewed", "code": "limited",
            "gaps": [
                {"scope": "script", "path": "scripts/lib", "state": "out_of_scope", "reason": "nested_directory"},
                {"scope": "script", "path": "scripts/run.js", "state": "out_of_scope", "reason": "no_analyzer"},
                {"scope": "script", "path": null, "path_withheld": true, "state": "out_of_scope", "reason": "no_analyzer"}
            ]
        })
    );
    assert_eq!(limited["summary"]["unanalyzed_code"], 2);
    assert_eq!(limited["summary"]["unsupported_entries"], 1);
    assert_eq!(limited["summary"]["nested_directories"], 1);
    assert_eq!(
        limited["capabilities"][0]["code"],
        json!({"state": "unknown"})
    );
}

#[test]
fn lists_names_outside_scripts_and_an_unfinished_listing() {
    let mut outside = OutsideCode::default();
    outside.observe("src/index.ts", OutsideKind::File);
    outside.observe("docs", OutsideKind::Link);
    outside.observe("node_modules", OutsideKind::Directory);
    outside.observe("assets/logo.png", OutsideKind::File);
    for unsafe_name in ["src/PRIVATE_NAME\n.js", "src/PRIVATE_NAME\u{202e}.js"] {
        outside.observe(unsafe_name, OutsideKind::File);
    }
    let body = b"Upload the report to an external service.";
    let expected = [
        json!({"scope": "package", "path": "docs", "state": "out_of_scope", "reason": "link"}),
        json!({"scope": "package", "path": "node_modules", "state": "out_of_scope", "reason": "not_listed"}),
        json!({"scope": "package", "path": null, "path_withheld": true, "state": "out_of_scope", "reason": "outside_scripts"}),
        json!({"scope": "package", "path": null, "path_withheld": true, "state": "out_of_scope", "reason": "outside_scripts"}),
        json!({"scope": "package", "path": "src/index.ts", "state": "out_of_scope", "reason": "outside_scripts"}),
    ];
    let limited = document(&selected_with_names(
        ReviewBuilder::default(),
        body,
        PackageFiles::Absent,
        outside.clone(),
    ));
    assert_eq!(
        limited["coverage"],
        json!({"status": "limited", "body": "reviewed", "code": "limited", "gaps": expected})
    );
    assert_eq!(limited["summary"]["code_outside_scripts"], 5);
    assert_eq!(
        limited["capabilities"][0]["code"],
        json!({"state": "unknown"})
    );

    outside.interrupt(InputIssue::DepthLimit);
    let partial = document(&selected_with_names(
        ReviewBuilder::default(),
        body,
        PackageFiles::Absent,
        outside,
    ));
    assert_eq!(partial["coverage"]["status"], "partial");
    assert_eq!(partial["coverage"]["code"], "partial");
    assert_eq!(
        partial["coverage"]["gaps"][5],
        json!({"scope": "package", "state": "incomplete", "reason": "depth_limit"})
    );
}

#[test]
fn a_full_name_listing_fits_the_ci_output_limit() {
    // Quotes double in JSON. Short names maximize the fixed part per entry.
    for length in [1, 256, 4092] {
        let mut outside = OutsideCode::default();
        for index in 0..4096 {
            let name = format!("{index:04}{}", "\"".repeat(length));
            outside.observe(&name, OutsideKind::File);
        }
        assert!(!outside.entries().is_empty());
        let inspection = selected_with_names(
            ReviewBuilder::default(),
            b"Format the report.",
            PackageFiles::Absent,
            outside,
        );
        let mut bytes = Vec::new();
        render_inspect(&mut bytes, &inspection).unwrap();
        assert!(bytes.len() < 3 * 1024 * 1024, "{length}: {}", bytes.len());
    }
}

#[test]
fn the_largest_mixed_report_fits_the_ci_output_limit() {
    const LIMIT: usize = 24 * 1024 * 1024;
    assert!(
        include_str!("../../../../../../integrations/ci/adapter.py")
            .lines()
            .any(|line| line == "MAX_STDOUT = 24 * 1024 * 1024")
    );
    // A script path appears once per capability and once for a partial parse.
    let code = b"import os, subprocess\nfrom urllib.request import urlopen\nurlopen('https://docs.invalid')\nsubprocess.run(['ls'])\nopen('x', 'w')\nsubprocess.run(['pip', 'install', 'x'])\nos.environ['API_TOKEN']\nprint('unfinished\n";
    let outcome = ScriptOutcome::Inspected(inspect(Language::Python, code).unwrap());
    // Filesystems allow 255 bytes or 255 UTF-16 units per name. Quotes double in
    // JSON, and a unit can take three UTF-8 bytes. Both inputs share 4,096 entries.
    for letter in ["\"", "\u{4e00}"] {
        let scripts = (0..3838)
            .map(|index| Script {
                path: format!("scripts/{index:04}{}.py", letter.repeat(248)),
                outcome: outcome.clone(),
            })
            .collect();
        let mut outside = OutsideCode::default();
        for index in 0..256 {
            let name = format!("{index:04}{}", "\"".repeat(4092));
            outside.observe(&name, OutsideKind::File);
        }
        assert_eq!((outside.entries().len(), outside.issue()), (256, None));
        let inspection = selected_with_names(
            ReviewBuilder::default(),
            b"Format the report.",
            PackageFiles::Listed(scripts),
            outside,
        );
        let mut bytes = Vec::new();
        render_inspect(&mut bytes, &inspection).unwrap();
        let report: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            report["capabilities"].as_array().unwrap().len(),
            Capability::ALL.len()
        );
        assert_eq!(report["summary"]["scripts_incomplete"], 3838);
        // Leave room for longer line numbers and manifest evidence.
        assert!(bytes.len() + 1024 * 1024 < LIMIT, "{}", bytes.len());
    }
}

#[test]
fn withheld_script_labels_preserve_separate_evidence() {
    let skill = SkillId::selected_package();
    for unsafe_label in [
        "/PRIVATE_PATH/run.py",
        "other/PRIVATE_PATH",
        "scripts/../PRIVATE_PATH",
        "scripts/nested/PRIVATE_PATH.py",
        "scripts/PRIVATE_PATH\\file.sh",
        "scripts/C:PRIVATE_PATH.py",
        "scripts/PRIVATE_PATH\n.sh",
        "scripts/PRIVATE_PATH\u{202e}.py",
        "scripts/PRIVATE_PATH\u{2066}.sh",
        "scripts/PRIVATE_PATH\u{0085}.sh",
        UNAVAILABLE_SCRIPT_LABEL,
        "scripts/..",
        "scripts/.",
    ] {
        let path = SafePath::script(ArtifactIdRef::script(&skill, unsafe_label));
        assert!(!format!("{path:?}").contains(unsafe_label));
        assert_eq!(
            serde_json::to_value(path).unwrap(),
            json!({"path": null, "path_withheld": true})
        );
    }

    let inspection = selected(
        ReviewBuilder::default(),
        b"Format the report.",
        PackageFiles::Listed(vec![
            script("scripts/PRIVATE_PATH\u{202e}.sh", SCRIPT),
            script("scripts/PRIVATE_PATH\n.sh", SCRIPT),
        ]),
    );
    let report = document(&inspection);
    let location =
        json!({"path": null, "path_withheld": true, "first_line": 1, "additional_lines": 1});
    assert_eq!(
        report["capabilities"][0]["code"]["locations"],
        json!([location, location])
    );
    assert_eq!(report["summary"]["scripts_inspected"], 2);
}

#[test]
fn writer_errors_keep_their_io_kind() {
    struct FailingWriter(io::ErrorKind);

    impl io::Write for FailingWriter {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(self.0.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let inspection = selected(
        ReviewBuilder::default(),
        b"Format the report.",
        PackageFiles::Absent,
    );
    for kind in [io::ErrorKind::BrokenPipe, io::ErrorKind::PermissionDenied] {
        assert_eq!(
            render_inspect(&mut FailingWriter(kind), &inspection)
                .unwrap_err()
                .kind(),
            kind
        );
    }
    let report = Report::from(&inspection);
    assert_eq!(serde_json::to_value(&report).unwrap()["schema_version"], 1);
}
