use std::collections::{BTreeMap, BTreeSet};

use zorki_core::evidence::Capability;
use zorki_core::inventory::SkillId;
use zorki_core::rules;

use super::{CapabilityLabel, Case, FindingLabel, LabelsForCase, Manifest, valid_id};
use crate::model::{
    CoverageIndex, Expected, Key, Kind, Observation, Pair, State, Target, TextState,
    coverage_state, group_is_assessable,
};

struct CaseInputs<'a> {
    ids: BTreeSet<String>,
    coverage_keys: BTreeSet<(&'a str, &'a str)>,
    skills: usize,
}

fn valid_path(path: &str) -> bool {
    !path.is_empty()
        && path.split('/').all(|segment| {
            !matches!(segment, "" | "." | "..")
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        })
}

fn validate_inputs(case: &Case) -> Result<CaseInputs<'_>, &'static str> {
    let mut ids = BTreeSet::new();
    let mut identities = BTreeSet::new();
    let mut coverage_keys = BTreeSet::new();
    let mut skills = 0;
    for skill in &case.skills {
        if !valid_id(&skill.id)
            || !valid_path(&skill.folder)
            || skill.folder.contains('/')
            || skill.name.as_deref().is_some_and(|name| !valid_id(name))
            || !ids.insert(skill.id.clone())
            || !identities.insert(skill.identity())
        {
            return Err("Invalid or duplicate Skill identity.");
        }
        let included = case.scope.includes(skill.scope.into());
        skills += usize::from(included);
        coverage_keys.insert((skill.id.as_str(), "SKILL.md"));
        let mut paths = BTreeSet::new();
        for script in &skill.scripts {
            if !valid_path(&script.path)
                || script
                    .path
                    .strip_prefix("scripts/")
                    .is_none_or(|name| name.contains('/'))
                || !paths.insert(&script.path)
            {
                return Err("Invalid or duplicate script path.");
            }
            if included && !matches!(skill.manifest, Manifest::Unreadable) {
                coverage_keys.insert((skill.id.as_str(), script.path.as_str()));
            }
        }
        if included && matches!(skill.manifest, Manifest::Unreadable) {
            coverage_keys.insert((skill.id.as_str(), "scripts/"));
        }
    }
    let mut link_ids = BTreeSet::new();
    for link in &case.links {
        if !valid_id(&link.id)
            || !valid_id(&link.path)
            || ids.contains(&link.id)
            || !link_ids.insert(&link.id)
            || link
                .target
                .as_ref()
                .is_some_and(|skill| !ids.contains(skill))
            || !identities.insert(SkillId {
                source: link.source(),
                relative_path: format!("{}/SKILL.md", link.path).parse().unwrap(),
            })
        {
            return Err("Invalid or duplicate link identity.");
        }
        coverage_keys.insert((link.id.as_str(), link.path.as_str()));
    }
    Ok(CaseInputs {
        ids,
        coverage_keys,
        skills,
    })
}

pub(super) fn validate_case(case: &Case, labels: LabelsForCase) -> Result<Expected, &'static str> {
    let inputs = validate_inputs(case)?;
    let mut coverage = CoverageIndex::new();
    for loc in &labels.coverage {
        let key = (loc.0.as_str(), loc.1.as_str());
        if !inputs.coverage_keys.contains(&key) || coverage.insert(key, loc.2).is_some() {
            return Err("Unknown or duplicate coverage label.");
        }
    }
    if coverage.len() != inputs.coverage_keys.len() {
        return Err("Each attempted or excluded input needs a coverage label.");
    }
    let mut through = BTreeMap::new();
    for (skill, file, line) in labels.assessed_through {
        let key = (skill, file);
        if line == 0
            || coverage_state(&coverage, &key.0, &key.1) != State::SyntaxPartial
            || through.insert(key, line).is_some()
        {
            return Err("Invalid partial assessment boundary.");
        }
    }
    for (&(skill, file), state) in &coverage {
        if *state == State::SyntaxPartial && !through.contains_key(&(skill.into(), file.into())) {
            return Err("Partial script needs an explicit assessed prefix.");
        }
    }
    let evidence = validate_observations(
        labels.findings,
        labels.capabilities,
        &coverage,
        &through,
        &inputs.ids,
    )?;
    let neutral: BTreeSet<_> = labels.neutral.iter().cloned().collect();
    if neutral.len() != labels.neutral.len() || !neutral.is_subset(&inputs.ids) || evidence.iter().any(|item| {
        matches!(&item.key, Key::Finding { target: Target::Skill(skill), .. } if neutral.contains(skill))
            || matches!(&item.key, Key::Finding { target: Target::Group(group), .. } if group.iter().any(|member| neutral.contains(member)))
    }) {
        return Err("Invalid neutral-package annotation.");
    }
    let pairs = expected_pairs(&evidence, &coverage);
    let bodies = coverage
        .iter()
        .filter(|&((_, path), state)| *path == "SKILL.md" && *state == State::Complete)
        .count();
    let mut coverage = labels.coverage;
    coverage.sort_unstable();
    Ok(Expected {
        skills: inputs.skills,
        bodies,
        evidence,
        coverage,
        pairs,
        neutral,
        assessed_through: through,
    })
}

fn validate_observations(
    findings: Vec<FindingLabel>,
    capabilities: Vec<CapabilityLabel>,
    coverage: &CoverageIndex<'_>,
    through: &BTreeMap<(String, String), usize>,
    ids: &BTreeSet<String>,
) -> Result<Vec<Observation>, &'static str> {
    let mut evidence = Vec::new();
    for label in findings {
        let rule = rules::rule(&label.rule).ok_or("Unknown SKL rule.")?;
        let target = match (label.skill, label.group, label.at) {
            (Some(skill), None, Some([line, _]))
                if line > 0
                    && rule
                        .sources
                        .contains(&zorki_core::rules::RuleSource::ManifestInstruction)
                    && coverage_state(coverage, &skill, "SKILL.md") == State::Complete =>
            {
                Target::Skill(skill)
            }
            (None, Some(group), None)
                if rule
                    .sources
                    .contains(&zorki_core::rules::RuleSource::ManifestComparison)
                    && group.len() >= 2
                    && group.is_sorted_by(|left, right| left < right)
                    && group.iter().all(|skill| ids.contains(skill)) =>
            {
                if !group_is_assessable(&group, coverage) {
                    return Err("SKL-003 requires at least two reviewed bodies.");
                }
                Target::Group(group)
            }
            _ => return Err("Invalid SKL target or location."),
        };
        evidence.push(Observation {
            key: Key::Finding {
                rule: label.rule,
                target,
            },
            at: label.at,
        });
    }
    for label in capabilities {
        let key = (label.skill.clone(), label.file.clone());
        let Some(state) = coverage.get(&(key.0.as_str(), key.1.as_str())) else {
            return Err("CAP references an unknown input.");
        };
        if !Capability::ALL.iter().any(|id| id.id() == label.category)
            || label.at[0] == 0
            || !state.admits(through.get(&key).copied(), Some(label.at[0]))
            || (label.kind.code() && !label.file.starts_with("scripts/"))
            || (!label.kind.code() && label.file != "SKILL.md")
            || (label.kind == Kind::Python && !label.file.ends_with(".py"))
            || (label.kind == Kind::Shell
                && !label.file.ends_with(".sh")
                && !label.file.ends_with(".bash"))
        {
            return Err("Invalid CAP identity, source or location.");
        }
        evidence.push(Observation {
            key: Key::Capability {
                category: label.category,
                skill: label.skill,
                kind: label.kind,
                file: label.file,
            },
            at: Some(label.at),
        });
    }
    evidence.sort_unstable();
    if !evidence.is_sorted_by(|left, right| left.key < right.key) {
        return Err("Duplicate expected observation.");
    }
    Ok(evidence)
}

fn expected_pairs(evidence: &[Observation], coverage: &CoverageIndex<'_>) -> Vec<Pair> {
    let mut text = BTreeMap::<(&str, &str), (bool, bool)>::new();
    let mut code = BTreeSet::new();
    for item in evidence {
        if let Key::Capability {
            category,
            skill,
            kind,
            ..
        } = &item.key
        {
            let key = (skill.as_str(), category.as_str());
            match kind {
                Kind::Instruction => text.entry(key).or_default().0 = true,
                Kind::ShellExample => text.entry(key).or_default().1 = true,
                _ => {
                    code.insert(key);
                }
            }
        }
    }
    code.into_iter()
        .map(|(skill, category)| {
            let body = coverage_state(coverage, skill, "SKILL.md") == State::Complete;
            let state = match (
                body,
                text.get(&(skill, category)).copied().unwrap_or_default(),
            ) {
                (false, _) => TextState::Unknown,
                (true, (false, false)) => TextState::Absent,
                (true, (false, true)) => TextState::ExampleOnly,
                (true, (true, false)) => TextState::Direct,
                (true, (true, true)) => TextState::DirectAndExample,
            };
            Pair {
                skill: skill.into(),
                category: category.into(),
                text: state,
            }
        })
        .collect()
}
