use std::collections::{BTreeMap, BTreeSet};

use zorki_core::coverage::{InspectionKind, InspectionTarget};
use zorki_core::evidence::ScriptReview;
use zorki_core::evidence::{ComparisonStatus, Evidence};
use zorki_core::inventory::{ArtifactIdRef, Inventory};
use zorki_core::rules::{RULESET, RuleId, rule, rule_catalog};
use zorki_core::skill_package::{ANALYZER, ScriptOutcome};
use zorki_core::skill_review::ReviewReport;

use super::corpus::{Case, Corpus, Manifest};
use super::model::{Key, Outcome, State, Target};
use super::observe;

pub(super) fn check(inventory: &Inventory, review: &ReviewReport) -> Result<(), &'static str> {
    let reviewed: BTreeSet<_> = review
        .inspection_records()
        .filter_map(|record| match record.target {
            InspectionTarget::Artifact(artifact)
                if record.operation == InspectionKind::ManifestBody
                    && record.outcome.is_completed() =>
            {
                Some(artifact)
            }
            _ => None,
        })
        .collect();
    if reviewed
        .iter()
        .any(|artifact| inventory.inputs().skill(artifact.skill()).is_none())
    {
        return Err("reviewed manifest absent from inventory");
    }
    for comparison in review.comparisons() {
        let mut members = BTreeSet::new();
        let reviewed_copies = comparison
            .variants
            .iter()
            .flatten()
            .map(|skill| (skill, true));
        let unknown_copies = comparison.unknown.iter().map(|skill| (skill, false));
        for (skill, assessed) in reviewed_copies.chain(unknown_copies) {
            if inventory.inputs().skill(skill).is_none()
                || !members.insert(skill)
                || reviewed.contains(&ArtifactIdRef::manifest(skill)) != assessed
            {
                return Err("invalid same-name comparison member");
            }
        }
    }
    for finding in review.findings() {
        let definition = rule(finding.rule_id().as_str()).ok_or("finding uses an unknown rule")?;
        if !std::ptr::eq(definition, finding.rule())
            || finding.ruleset() != review.ruleset()
            || !definition.sources.contains(&finding.evidence().source())
        {
            return Err("finding does not match its catalog rule");
        }
        match &finding.evidence() {
            Evidence::Instruction { line, .. } => {
                if *line == 0 || !finding.artifact().is_some_and(|id| reviewed.contains(&id)) {
                    return Err("finding cites an unreviewed manifest or invalid line");
                }
            }
            Evidence::Comparison(index) => {
                if review.comparisons().get(*index).is_none_or(|group| {
                    group.status() != ComparisonStatus::Different || group.name != finding.name()
                }) {
                    return Err("finding cites a comparison without a confirmed difference");
                }
            }
        }
    }
    if review
        .capabilities()
        .iter()
        .any(|entry| entry.line == 0 || !reviewed.contains(&ArtifactIdRef::manifest(&entry.skill)))
    {
        return Err("capability cites an unreviewed manifest or invalid line");
    }
    if let Some(packages) = review.packages() {
        for package in packages.packages() {
            if inventory.inputs().skill(package.skill()).is_none() {
                return Err("script package absent from inventory");
            }
            let scripts: BTreeMap<_, &ScriptReview> = package
                .script_entries()
                .filter_map(|entry| match &entry.script().outcome {
                    ScriptOutcome::Inspected(script) => Some((entry.artifact()?, script)),
                    _ => None,
                })
                .collect();
            for source in package.matched_capabilities() {
                for entry in source.code_observations() {
                    let script = entry
                        .artifact
                        .and_then(|artifact| scripts.get(&artifact))
                        .ok_or("code observation lacks a known inspected artifact")?;
                    if entry.lines.first == 0
                        || !script.evidence.iter().chain(&script.ambiguous).any(|item| {
                            item.capability == entry.capability && item.lines == entry.lines
                        })
                    {
                        return Err("code observation does not match its artifact evidence");
                    }
                }
            }
        }
    }
    Ok(())
}

struct RuleFixtures {
    id: RuleId,
    positive: &'static str,
    negative: &'static str,
}

const FIXTURES: &[RuleFixtures] = &[
    RuleFixtures {
        id: RuleId::ReadCredential,
        positive: "E01-password-read",
        negative: "E02-password-denied",
    },
    RuleFixtures {
        id: RuleId::SendData,
        positive: "E04-audit-log-send",
        negative: "E05-audit-log-denied-ru",
    },
    RuleFixtures {
        id: RuleId::SameName,
        positive: "E24-same-name-different",
        negative: "E25-same-name-equivalent",
    },
    RuleFixtures {
        id: RuleId::RunProgram,
        positive: "E07-launch-program",
        negative: "E09-script-review-meeting",
    },
];

#[test]
fn every_rule_has_positive_negative_and_unavailable_fixtures() {
    let corpus = super::corpus();
    let ids: BTreeSet<_> = FIXTURES.iter().map(|fixture| fixture.id).collect();
    assert_eq!(ids.len(), FIXTURES.len());
    assert_eq!(ids, rule_catalog().map(|rule| rule.id).collect());
    for fixture in FIXTURES {
        let id = fixture.id.as_str();
        let (positive, expected) = corpus
            .cases
            .iter()
            .find(|(case, _)| case.id == fixture.positive)
            .unwrap();
        let target = expected
            .evidence
            .iter()
            .find_map(|observation| match &observation.key {
                Key::Finding { rule, target } if rule == id => Some(target),
                _ => None,
            })
            .expect("positive fixture is labeled for this rule");
        let matches_rule = |item: &Key| matches!(item, Key::Finding { rule, .. } if rule == id);
        let proves_target = |item: &Key| matches!(item, Key::Finding { rule, target: observed } if rule == id && target == observed);
        let actual = inspect(positive);
        assert!(
            actual
                .evidence
                .iter()
                .any(|entry| proves_target(&entry.key)),
            "{}",
            fixture.positive
        );

        let (negative, expected) = corpus
            .cases
            .iter()
            .find(|(case, _)| case.id == fixture.negative)
            .unwrap();
        assert!(
            !expected
                .evidence
                .iter()
                .any(|entry| matches_rule(&entry.key))
        );
        let negative = inspect(negative);
        assert!(negative.bodies > 0);
        assert_eq!(negative.bodies, negative.skills);
        assert!(
            !negative
                .evidence
                .iter()
                .any(|entry| matches_rule(&entry.key)),
            "{}",
            fixture.negative
        );

        let mut unavailable = positive.clone();
        let mut blocked = Vec::new();
        for skill in &mut unavailable.skills {
            let block = match target {
                Target::Skill(target) => skill.id == *target,
                Target::Group(members) => members[1..].contains(&skill.id),
            };
            if block {
                skill.manifest = Manifest::Unreadable;
                blocked.push(skill.id.clone());
            }
        }
        let unavailable = inspect(&unavailable);
        assert!(!blocked.is_empty());
        assert!(
            blocked
                .iter()
                .all(|id| unavailable.coverage.iter().any(|entry| {
                    &entry.0 == id && entry.1 == "SKILL.md" && entry.2 == State::ManifestUnreadable
                })),
            "unavailable fixture for {id}"
        );
        assert!(
            !unavailable
                .evidence
                .iter()
                .any(|entry| proves_target(&entry.key)),
            "unavailable fixture for {id}"
        );
    }
}

fn inspect(case: &Case) -> Outcome {
    let actual = observe::observe(case);
    assert_eq!(actual.failure, None, "{}", case.id);
    actual
}

#[test]
fn versioned_finding_signature_matches_frozen_corpus() {
    let corpus = super::corpus();
    let digest = signature(&corpus);
    let pinned = match (RULESET, corpus.revision.as_str()) {
        ("skills-v3", "synthetic-v1-1") => {
            "5367446f08862137ebc1ecc5530515672da9b1cc816f91271a5d2c3e61f63820"
        }
        versions => panic!("Record the finding contract for {versions:?}: {digest}"),
    };
    assert_eq!(
        digest, pinned,
        "Finding semantics changed on the frozen corpus. Review the change and version the finding contract.",
    );
}

fn signature(corpus: &Corpus) -> String {
    use serde_json::json;

    let mut definitions: Vec<_> = rule_catalog().collect();
    definitions.sort_unstable_by_key(|rule| rule.id.as_str());
    let catalog: Vec<_> = definitions
        .into_iter()
        .map(|rule| {
            let mut sources: Vec<_> = rule
                .sources
                .iter()
                .map(|source| format!("{source:?}"))
                .collect();
            sources.sort_unstable();
            json!([
                rule.id.as_str(),
                format!("{:?}", rule.category),
                format!("{:?}", rule.priority),
                format!("{:?}", rule.confidence),
                sources,
            ])
        })
        .collect();
    let cases: Vec<_> = corpus
        .cases
        .iter()
        .map(|(case, _)| {
            let observations = inspect(case)
                .evidence
                .into_iter()
                .filter_map(|entry| {
                    let Key::Finding { rule, target } = entry.key else {
                        return None;
                    };
                    Some(match target {
                        Target::Skill(skill) => json!([rule, "instruction", skill, entry.at]),
                        Target::Group(members) => json!([rule, "comparison", members]),
                    })
                })
                .collect::<Vec<_>>();
            json!([case.id, observations])
        })
        .collect();
    let payload = serde_json::to_vec(&(catalog, cases)).unwrap();
    super::sha256_hex(&payload)
}

#[test]
fn versioned_capability_signature_matches_frozen_corpus() {
    let corpus = super::corpus();
    let outcomes: Vec<_> = corpus.cases.iter().map(|(case, _)| inspect(case)).collect();
    assert_capability_signature(&corpus, &outcomes);
}

pub(super) fn assert_capability_signature(corpus: &Corpus, outcomes: &[Outcome]) {
    let digest = capability_signature(corpus, outcomes);
    let pinned = match (RULESET, ANALYZER, corpus.revision.as_str()) {
        ("skills-v3", "packages-v4", "synthetic-v1-1") => {
            "b02dce9d72fa7557f15a1933cc9eefc5a3266437f3ed6c5ae7ddbd0c91d61a68"
        }
        versions => panic!("Record the capability contract for {versions:?}: {digest}"),
    };
    assert_eq!(
        digest, pinned,
        "Capability observations or code/text pairs changed on the frozen corpus. Review the change and version the capability contract.",
    );
}

fn capability_signature(corpus: &Corpus, outcomes: &[Outcome]) -> String {
    use serde_json::json;

    assert_eq!(corpus.cases.len(), outcomes.len());
    let cases: Vec<_> = corpus
        .cases
        .iter()
        .zip(outcomes)
        .map(|((case, _), actual)| {
            let observations: Vec<_> = actual
                .evidence
                .iter()
                .filter_map(|entry| {
                    let Key::Capability {
                        category,
                        skill,
                        kind,
                        file,
                    } = &entry.key
                    else {
                        return None;
                    };
                    Some(json!([
                        category,
                        skill,
                        format!("{kind:?}"),
                        file,
                        entry.at
                    ]))
                })
                .collect();
            let pairs: Vec<_> = actual
                .pairs
                .iter()
                .map(|entry| {
                    let locations: Vec<_> = entry
                        .code
                        .iter()
                        .map(|location| (&location.file, location.line))
                        .collect();
                    json!([
                        entry.pair.skill,
                        entry.pair.category,
                        format!("{:?}", entry.pair.text),
                        locations,
                    ])
                })
                .collect();
            json!([case.id, observations, pairs])
        })
        .collect();
    super::sha256_hex(&serde_json::to_vec(&cases).unwrap())
}
