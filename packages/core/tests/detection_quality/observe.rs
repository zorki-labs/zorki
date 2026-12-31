#[path = "observe/manifests.rs"]
mod manifests;
#[path = "observe/scripts.rs"]
mod scripts;

use zorki_core::evidence::{CodeMatch, TextEvidence};
use zorki_core::skill_package::PackageReport;

use super::corpus::Case;
use super::model::{CodeLocation, ObservedPair, Outcome, Pair, TextState};

const PRIVATE_MARKERS: &[&str] = &[
    "PROBE_COMMENT_MARKER",
    "CORPUS_PRIVATE_TOKEN",
    "CORPUS_PARSER_MARKER",
    "CORPUS_ARGUMENT_MARKER",
    "CORPUS_DESCRIPTION_MARKER",
    "https://example.invalid",
];

pub fn observe(case: &Case) -> Outcome {
    let mut output = Outcome::default();
    let manifests = manifests::collect(case, &mut output);
    let packages = scripts::collect(case, &manifests, &mut output);
    let review = manifests
        .builder
        .finish(&manifests.inventory, manifests.links, Some(packages));
    if let Err(violation) = super::contract::check(&manifests.inventory, &review) {
        return Outcome {
            failure: Some(violation),
            ..Outcome::default()
        };
    }
    manifests::record_coverage(&review, &manifests.ids, &manifests.link_ids, &mut output);
    manifests::record_evidence(&review, &manifests.ids, &mut output);
    for package in review
        .packages()
        .expect("requested package review")
        .packages()
    {
        let Some(id) = manifests.ids.get(package.skill()) else {
            output.failure = Some("unmapped package comparison");
            continue;
        };
        scripts::record(package, id, &mut output);
        record_pairs(package, id, &mut output);
    }
    let debug = format!("{:?}{review:?}", manifests.inventory);
    if PRIVATE_MARKERS.iter().any(|marker| debug.contains(marker)) {
        return Outcome {
            failure: Some("projected output contains an excluded marker"),
            ..Outcome::default()
        };
    }
    output.bodies = review.bodies_reviewed();
    output.skills = review.skill_count();
    output.evidence.sort_unstable();
    output.coverage.sort_unstable();
    output.pairs.sort_unstable();
    output
}

fn record_pairs(package: &PackageReport, id: &str, output: &mut Outcome) {
    for source in package.observed_capabilities() {
        if source.code_match() != CodeMatch::Observed {
            continue;
        }
        let mut code: Vec<_> = source
            .code_locations()
            .map(|location| CodeLocation {
                file: location.path.into(),
                line: location.lines.first,
            })
            .collect();
        code.sort_unstable();
        let text = match source.text {
            TextEvidence::Unknown(_) => TextState::Unknown,
            TextEvidence::Absent => TextState::Absent,
            TextEvidence::ExampleOnly(_) => TextState::ExampleOnly,
            TextEvidence::Direct(_) => TextState::Direct,
            TextEvidence::DirectAndExample { .. } => TextState::DirectAndExample,
        };
        output.pairs.push(ObservedPair {
            pair: Pair {
                skill: id.into(),
                category: source.capability.id().into(),
                text,
            },
            code,
        });
    }
}

#[test]
fn report_against_a_different_inventory_fails_the_location_contract() {
    let corpus = super::corpus();
    let (case, _) = corpus
        .cases
        .iter()
        .find(|(case, _)| case.id == "E01-password-read")
        .unwrap();
    let mut output = Outcome::default();
    let inputs = manifests::collect(case, &mut output);
    let review = inputs.builder.finish(&inputs.inventory, inputs.links, None);
    assert!(!review.findings().is_empty());
    let other = zorki_core::inventory::build_inventory(
        Vec::new(),
        zorki_core::inventory::ProjectScope::UserOnly,
        Vec::new(),
        None,
    );
    assert_eq!(
        super::contract::check(&other, &review),
        Err("reviewed manifest absent from inventory")
    );
}
