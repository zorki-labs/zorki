use std::collections::BTreeMap;

use zorki_core::MAX_INPUT_BYTES;
use zorki_core::coverage::Problem;
use zorki_core::evidence::Language;
use zorki_core::inventory::{InputIssue, MetadataIssue, SkillId};
use zorki_core::skill_package::{self, PackageFiles, PackageReport, Script, ScriptOutcome};

use super::manifests::ManifestInputs;
use crate::corpus::{Case, NETWORK, NEUTRAL, ScriptData};
use crate::model::{Coverage, Key, Kind, Observation, Outcome, State};

pub(super) fn collect(
    case: &Case,
    manifests: &ManifestInputs<'_>,
    output: &mut Outcome,
) -> BTreeMap<SkillId, PackageFiles> {
    let mut packages = BTreeMap::new();
    for input in &case.skills {
        let skill_id = input.identity();
        if !manifests.ids.contains_key(&skill_id) {
            continue;
        }
        let observed = manifests
            .inventory
            .inputs()
            .groups()
            .iter()
            .flat_map(|loc| &loc.skills)
            .find(|skill| *skill.id() == skill_id);
        let Some(observed) = observed else {
            output.failure = Some("observed manifest missing from inventory");
            continue;
        };
        let files = if observed
            .metadata()
            .iter()
            .any(|issue| matches!(issue, MetadataIssue::Read(_)))
        {
            PackageFiles::ManifestUnavailable
        } else if input.scripts.is_empty() {
            PackageFiles::Absent
        } else {
            PackageFiles::Listed(
                input
                    .scripts
                    .iter()
                    .map(|entry| Script {
                        path: entry.path.clone(),
                        outcome: inspect_script(&entry.path, &entry.input),
                    })
                    .collect(),
            )
        };
        packages.insert(skill_id, files);
    }
    packages
}

pub(super) fn record(package: &PackageReport, id: &str, output: &mut Outcome) {
    if package.body_status().is_ok() {
        output
            .coverage
            .push(Coverage(id.into(), "SKILL.md".into(), State::Complete));
    }
    let package_gap = match package.files() {
        PackageFiles::ManifestUnavailable => Some(State::ManifestUnavailable),
        PackageFiles::Skipped(_) => Some(State::OtherGap),
        PackageFiles::Absent | PackageFiles::Listed(_) => None,
    };
    if let Some(state) = package_gap {
        output
            .coverage
            .push(Coverage(id.into(), "scripts/".into(), state));
    }
    for entry in package.files().entries() {
        output.coverage.push(Coverage(
            id.into(),
            entry.path.clone(),
            script_state(&entry.outcome),
        ));
        if let ScriptOutcome::Inspected(script) = &entry.outcome {
            let kind = match script.language {
                Language::Python => Kind::Python,
                Language::Shell => Kind::Shell,
            };
            for item in &script.evidence {
                output.evidence.push(Observation {
                    key: Key::Capability {
                        category: item.capability.id().into(),
                        skill: id.into(),
                        kind,
                        file: entry.path.clone(),
                    },
                    at: Some([item.lines.first, item.lines.additional]),
                });
            }
        }
    }
}

fn inspect_script(path: &str, data: &ScriptData) -> ScriptOutcome {
    let language = if path.ends_with(".py") {
        Language::Python
    } else if path.ends_with(".sh") || path.ends_with(".bash") {
        Language::Shell
    } else {
        return ScriptOutcome::without_analyzer(path);
    };
    let oversized;
    let repeated;
    let bytes = match data {
        ScriptData::FormatterNeutral => NEUTRAL,
        ScriptData::FormatterNetwork => NETWORK,
        ScriptData::FormatterRepeat => {
            repeated = [NETWORK, b"urlopen('https://example.invalid/template')\n"].concat();
            &repeated
        }
        ScriptData::Text(text) => text.as_bytes(),
        ScriptData::Oversized => {
            oversized = vec![b' '; MAX_INPUT_BYTES + 1];
            &oversized
        }
        ScriptData::MalformedEncoding => b"# coding: cp1251\n\xff",
    };
    match skill_package::inspect(language, bytes) {
        Ok(report) => ScriptOutcome::Inspected(report),
        Err(issue) => ScriptOutcome::Skipped(issue),
    }
}

fn script_state(value: &ScriptOutcome) -> State {
    match value {
        ScriptOutcome::Inspected(report) => match report.problem {
            None => State::Complete,
            Some(Problem::MalformedSyntax | Problem::UnsupportedSyntax) => State::SyntaxPartial,
            Some(Problem::Budget) => State::AnalyzerLimit,
            Some(_) => State::OtherGap,
        },
        ScriptOutcome::Skipped(issue) => match issue {
            Problem::Input(InputIssue::FileLimit) => State::SizeLimit,
            Problem::Encoding => State::Encoding,
            Problem::Binary => State::Binary,
            _ => State::OtherGap,
        },
        ScriptOutcome::Unsupported | ScriptOutcome::UnanalyzedCode | ScriptOutcome::Nested => {
            State::Unsupported
        }
    }
}

#[test]
fn missing_package_input_is_reported_as_unexpected_coverage() {
    let corpus = crate::corpus();
    let (case, expected) = corpus
        .cases
        .iter()
        .find(|(case, _)| case.id == "E09-script-review-meeting")
        .unwrap();
    let mut output = Outcome::default();
    let manifests = super::manifests::collect(case, &mut output);
    let review =
        manifests
            .builder
            .finish(&manifests.inventory, manifests.links, Some(BTreeMap::new()));
    assert_eq!(review.coverage(), zorki_core::coverage::Coverage::Partial);
    let [package] = review.packages().unwrap().packages() else {
        panic!("expected one package");
    };
    assert_eq!(
        package.files(),
        &PackageFiles::Skipped(InputIssue::NotChecked)
    );
    output.skills = review.skill_count();
    output.bodies = review.bodies_reviewed();
    record(package, manifests.ids[package.skill()], &mut output);
    let score = crate::score::score(expected, &output);
    assert_eq!(score.status, crate::score::CaseStatus::UnexpectedCoverage);
    assert_eq!(
        score.coverage.actual_only,
        [&Coverage(
            "skill".into(),
            "scripts/".into(),
            State::OtherGap
        )],
    );
}
