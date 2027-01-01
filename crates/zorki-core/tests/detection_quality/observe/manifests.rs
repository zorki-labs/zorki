use std::collections::{BTreeMap, BTreeSet};

use zorki_core::coverage::SkipReason;
use zorki_core::evidence::{CapabilityEvidence, Evidence};
use zorki_core::inventory::{
    InputIssue, Inventory, MetadataIssue, Notice, ProjectScope, Resources, SkillId, SkillLocation,
    SourceId, build_inventory,
};
use zorki_core::skill_review::{ReviewBuilder, ReviewReport, ReviewedLink};

use crate::corpus::{Case, FORMATTER, Manifest, Selection, SkillInput};
use crate::model::{Coverage, Key, Kind, Observation, Outcome, State, Target};

pub(super) type SkillIds<'a> = BTreeMap<SkillId, &'a str>;

pub(super) struct ManifestInputs<'a> {
    pub(super) inventory: Inventory,
    pub(super) builder: ReviewBuilder,
    pub(super) ids: SkillIds<'a>,
    pub(super) links: Vec<ReviewedLink>,
    pub(super) link_ids: BTreeMap<(SourceId, &'a str), &'a str>,
}

const RESOURCES_NOT_CHECKED: Resources = Resources {
    scripts: Err(InputIssue::NotChecked),
    references: Err(InputIssue::NotChecked),
    assets: Err(InputIssue::NotChecked),
};

fn manifest(input: &SkillInput) -> Result<Vec<u8>, InputIssue> {
    let name = input.name.as_deref().unwrap_or(&input.folder);
    let description = input.description.as_ref().map_or_else(
        || "Check a synthetic fixture.".into(),
        |description| serde_json::to_string(description).expect("a string is valid JSON"),
    );
    let prefix = format!("---\nname: {name}\ndescription: {description}\n");
    let bytes = match &input.manifest {
        Manifest::Formatter(extra) => [FORMATTER, extra.as_bytes()].concat(),
        Manifest::Body(body) => {
            let text = format!("{prefix}---\n{body}\n");
            if input.crlf {
                text.replace('\n', "\r\n").into_bytes()
            } else {
                text.into_bytes()
            }
        }
        Manifest::InvalidUtf8 => [prefix.as_bytes(), b"---\n\xff"].concat(),
        Manifest::Unclosed => prefix.into_bytes(),
        Manifest::Unreadable => return Err(InputIssue::Unreadable),
    };
    Ok(bytes)
}

fn location(map: &mut BTreeMap<SourceId, SkillLocation>, source: SourceId) -> &mut SkillLocation {
    map.entry(source.clone()).or_insert_with(|| SkillLocation {
        source,
        label: "synthetic".into(),
        status: Ok(()),
        notices: Vec::new(),
        skills: Vec::new(),
    })
}

pub(super) fn collect<'a>(case: &'a Case, output: &mut Outcome) -> ManifestInputs<'a> {
    let mut builder = ReviewBuilder::default();
    let mut locations = BTreeMap::new();
    let mut ids = BTreeMap::new();
    let mut reviewed = BTreeSet::new();
    for input in &case.skills {
        if !case.scope.includes(input.scope.into()) {
            output.coverage.push(Coverage(
                input.id.clone(),
                "SKILL.md".into(),
                State::ScopeExcluded,
            ));
            continue;
        }
        let bytes = manifest(input);
        let id = input.identity();
        let skill = builder.inspect_skill(
            id.clone(),
            input.folder.clone(),
            bytes.as_deref().map_err(|issue| *issue),
            RESOURCES_NOT_CHECKED,
        );
        if builder.body_reviewed(&skill) {
            reviewed.insert(input.id.as_str());
        }
        ids.insert(id, input.id.as_str());
        location(&mut locations, skill.id().source.clone())
            .skills
            .push(skill);
    }
    let mut link_matches = Vec::new();
    let mut link_ids = BTreeMap::new();
    for link in &case.links {
        let source = link.source();
        if !case.scope.includes(source.scope) {
            output.coverage.push(Coverage(
                link.id.clone(),
                link.path.clone(),
                State::ScopeExcluded,
            ));
            continue;
        }
        location(&mut locations, source.clone())
            .notices
            .push(Notice {
                relative_path: Some(link.path.clone()),
                issue: InputIssue::Link,
                affects_skill_identity: true,
            });
        link_ids.insert((source.clone(), link.path.as_str()), link.id.as_str());
        // Model the filesystem adapter's result. The CLI integration suite checks link resolution.
        if link
            .target
            .as_deref()
            .is_some_and(|target| reviewed.contains(target))
        {
            link_matches.push(ReviewedLink {
                source,
                relative_path: link.path.clone(),
            });
        }
    }
    let scope = match case.scope {
        Selection::UserAndProject => ProjectScope::Selected,
        Selection::UserOnly => ProjectScope::UserOnly,
    };
    let inventory = build_inventory(Vec::new(), scope, locations.into_values().collect(), None);
    ManifestInputs {
        inventory,
        builder,
        ids,
        links: link_matches,
        link_ids,
    }
}

pub(super) fn record_coverage(
    review: &ReviewReport,
    ids: &SkillIds<'_>,
    link_ids: &BTreeMap<(SourceId, &str), &str>,
    output: &mut Outcome,
) {
    for gap in review.gaps() {
        let Some((source, path)) = gap.source().cloned().zip(gap.relative_path()) else {
            output.failure = Some("unmapped manifest coverage gap");
            continue;
        };
        if let Some(id) = link_ids.get(&(source.clone(), path)) {
            output
                .coverage
                .push(Coverage((*id).into(), path.into(), State::UnverifiedLink));
            continue;
        }
        let Ok(relative_path) = path.parse() else {
            output.failure = Some("unmapped manifest coverage gap");
            continue;
        };
        let key = SkillId {
            source,
            relative_path,
        };
        let Some(id) = ids.get(&key) else {
            output.failure = Some("unmapped manifest coverage gap");
            continue;
        };
        let state = match gap.reason {
            SkipReason::InvalidUtf8 => State::BodyInvalidUtf8,
            SkipReason::UnclosedFrontmatter => State::BodyUnclosed,
            SkipReason::Input(InputIssue::Unreadable) => State::ManifestUnreadable,
            SkipReason::Input(InputIssue::FileLimit) => State::SizeLimit,
            _ => State::OtherGap,
        };
        output
            .coverage
            .push(Coverage((*id).into(), "SKILL.md".into(), state));
    }
    for link in review.reviewed_links() {
        if let Some(id) = link_ids.get(&(link.source.clone(), link.relative_path.as_str())) {
            output.coverage.push(Coverage(
                (*id).into(),
                link.relative_path.clone(),
                State::SharedLink,
            ));
        } else {
            output.failure = Some("unmapped shared link");
        }
    }
}

pub(super) fn record_evidence(review: &ReviewReport, ids: &SkillIds<'_>, output: &mut Outcome) {
    for finding in review.findings() {
        let (target, at) = match &finding.evidence() {
            Evidence::Instruction {
                skill,
                line,
                additional_lines,
            } => {
                let Some(id) = ids.get(skill) else {
                    output.failure = Some("unmapped security finding");
                    continue;
                };
                (
                    Target::Skill((*id).into()),
                    Some([*line, *additional_lines]),
                )
            }
            Evidence::Comparison(index) => {
                let Some(group) = review.comparisons().get(*index) else {
                    output.failure = Some("missing same-name comparison");
                    continue;
                };
                let members = group
                    .variants
                    .iter()
                    .flatten()
                    .chain(&group.unknown)
                    .map(|skill| ids.get(skill).map(|id| (*id).into()))
                    .collect::<Option<Vec<_>>>();
                let Some(mut members) = members else {
                    output.failure = Some("unmapped same-name identity");
                    continue;
                };
                members.sort_unstable();
                (Target::Group(members), None)
            }
        };
        output.evidence.push(Observation {
            key: Key::Finding {
                rule: finding.rule_id().as_str().into(),
                target,
            },
            at,
        });
    }
    for item in review.capabilities() {
        let Some(id) = ids.get(&item.skill) else {
            output.failure = Some("unmapped manifest capability");
            continue;
        };
        let kind = match item.kind {
            CapabilityEvidence::Instruction => Kind::Instruction,
            CapabilityEvidence::ShellExample => Kind::ShellExample,
        };
        output.evidence.push(Observation {
            key: Key::Capability {
                category: item.capability.id().into(),
                skill: (*id).into(),
                kind,
                file: "SKILL.md".into(),
            },
            at: Some([item.line, item.additional_lines]),
        });
    }
}

#[test]
fn description_fixture_exercises_frontmatter_redaction() {
    let corpus = crate::corpus();
    let (case, _) = corpus
        .cases
        .iter()
        .find(|(case, _)| case.id == "E56-description-redaction")
        .unwrap();
    let input = &case.skills[0];
    let bytes = manifest(input).unwrap();
    let skill = zorki_core::inventory::inspect_skill(
        input.identity(),
        input.folder.clone(),
        Ok(&bytes),
        RESOURCES_NOT_CHECKED,
    );
    assert_eq!(skill.metadata(), [MetadataIssue::DescriptionOmitted]);
    assert_eq!(skill.description(), None);
    assert_eq!(super::observe(case).failure, None);
}
