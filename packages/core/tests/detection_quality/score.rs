use std::collections::{BTreeMap, BTreeSet};

use super::model::{
    Coverage, CoverageIndex, Expected, Key, Observation, Outcome, Pair, State, Target,
    coverage_state, group_is_assessable,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Match {
    TruePositive,
    FalsePositive,
    FalseNegative,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Counts {
    pub tp: usize,
    pub fp: usize,
    pub fn_: usize,
}

impl Counts {
    pub fn add(&mut self, matched: Match) {
        match matched {
            Match::TruePositive => self.tp += 1,
            Match::FalsePositive => self.fp += 1,
            Match::FalseNegative => self.fn_ += 1,
        }
    }

    pub fn precision(self) -> Option<f64> {
        ratio(self.tp, self.tp + self.fp)
    }

    pub fn recall(self) -> Option<f64> {
        ratio(self.tp, self.tp + self.fn_)
    }

    pub fn f1(self) -> Option<f64> {
        ratio(2 * self.tp, 2 * self.tp + self.fp + self.fn_)
    }
}

pub fn ratio(numerator: usize, denominator: usize) -> Option<f64> {
    if denominator == 0 {
        return None;
    }
    Some(numerator as f64 / denominator as f64)
}

#[derive(Debug, Eq, PartialEq)]
pub struct Event<'a> {
    pub matched: Match,
    pub observation: &'a Observation,
    pub actual_at: Option<[usize; 2]>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct CoverageDiff<'a> {
    pub expected_only: Vec<&'a Coverage>,
    pub actual_only: Vec<&'a Coverage>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct PairDiff<'a> {
    pub matched: usize,
    pub expected_only: Vec<&'a Pair>,
    pub actual_only: Vec<&'a Pair>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum CaseStatus {
    Complete,
    ExpectedPartial,
    UnexpectedCoverage,
    Failed,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Score<'a> {
    pub events: Vec<Event<'a>>,
    pub unscored: Vec<&'a Observation>,
    pub coverage: CoverageDiff<'a>,
    pub pairs: PairDiff<'a>,
    pub status: CaseStatus,
    pub count_mismatch: bool,
    pub neutral_assessed: usize,
    pub neutral_excluded: usize,
    pub neutral_flagged: BTreeSet<&'a str>,
    pub failure: Option<&'static str>,
}

fn capability_is_assessable(
    expected: &Expected,
    coverage: &CoverageIndex<'_>,
    skill: &str,
    file: &str,
    line: Option<usize>,
) -> bool {
    let through = expected
        .assessed_through
        .get(&(skill.into(), file.into()))
        .copied();
    coverage_state(coverage, skill, file).admits(through, line)
}

fn assessable(
    observation: &Observation,
    expected: &Expected,
    coverage: &CoverageIndex<'_>,
) -> bool {
    match &observation.key {
        Key::Finding {
            target: Target::Skill(skill),
            ..
        } => coverage_state(coverage, skill, "SKILL.md") == State::Complete,
        Key::Finding {
            target: Target::Group(group),
            ..
        } => group_is_assessable(group, coverage),
        Key::Capability { skill, file, .. } => capability_is_assessable(
            expected,
            coverage,
            skill,
            file,
            observation.at.map(|at| at[0]),
        ),
    }
}

fn match_observations<'a>(
    expected: &'a [Observation],
    actual: impl Iterator<Item = &'a Observation>,
) -> Vec<Event<'a>> {
    let mut actual_by_key = BTreeMap::<&Key, Vec<&Observation>>::new();
    for item in actual {
        actual_by_key.entry(&item.key).or_default().push(item);
    }
    let mut events = Vec::new();
    for expected in expected {
        let bucket = actual_by_key.get_mut(&expected.key);
        let matched = bucket.and_then(|items| {
            let index = items
                .iter()
                .position(|item| item.at == expected.at)
                .unwrap_or(0);
            (!items.is_empty()).then(|| items.remove(index))
        });
        events.push(Event {
            matched: if matched.is_some() {
                Match::TruePositive
            } else {
                Match::FalseNegative
            },
            observation: expected,
            actual_at: matched.and_then(|item| item.at),
        });
    }
    for observation in actual_by_key.into_values().flatten() {
        events.push(Event {
            matched: Match::FalsePositive,
            observation,
            actual_at: observation.at,
        });
    }
    events
}

fn differences<'a, T: Ord>(
    expected: &'a [T],
    actual: impl Iterator<Item = &'a T>,
) -> (usize, Vec<&'a T>, Vec<&'a T>) {
    let mut remaining = BTreeMap::<&T, usize>::new();
    for item in actual {
        *remaining.entry(item).or_default() += 1;
    }
    let expected_only = expected
        .iter()
        .filter(|item| {
            if let Some(count) = remaining.get_mut(item)
                && *count > 0
            {
                *count -= 1;
                return false;
            }
            true
        })
        .collect::<Vec<_>>();
    let actual_only = remaining
        .into_iter()
        .flat_map(|(item, count)| std::iter::repeat_n(item, count))
        .collect();
    (
        expected.len() - expected_only.len(),
        expected_only,
        actual_only,
    )
}

pub fn score<'a>(expected: &'a Expected, actual: &'a Outcome) -> Score<'a> {
    let (_, expected_only, actual_only) = differences(&expected.coverage, actual.coverage.iter());
    let coverage = CoverageDiff {
        expected_only,
        actual_only,
    };
    let expected_partial = expected.coverage.iter().any(|entry| entry.2.gap());
    let count_mismatch = (expected.bodies, expected.skills) != (actual.bodies, actual.skills);
    let status = if actual.failure.is_some() {
        CaseStatus::Failed
    } else if count_mismatch
        || !coverage.expected_only.is_empty()
        || !coverage.actual_only.is_empty()
    {
        CaseStatus::UnexpectedCoverage
    } else if expected_partial {
        CaseStatus::ExpectedPartial
    } else {
        CaseStatus::Complete
    };
    let inputs: BTreeMap<_, _> = expected
        .coverage
        .iter()
        .map(|loc| ((loc.0.as_str(), loc.1.as_str()), loc.2))
        .collect();
    let (observed, unscored): (Vec<_>, Vec<_>) = actual
        .evidence
        .iter()
        .filter(|_| actual.failure.is_none())
        .partition(|item| assessable(item, expected, &inputs));
    let events = match_observations(&expected.evidence, observed.into_iter());
    let pairs_observed = actual.pairs.iter().filter_map(|observed| {
        if actual.failure.is_some() {
            return None;
        }
        let pair = &observed.pair;
        observed
            .code
            .iter()
            .any(|location| {
                capability_is_assessable(
                    expected,
                    &inputs,
                    &pair.skill,
                    &location.file,
                    Some(location.line),
                )
            })
            .then_some(pair)
    });
    let (matched, expected_only, actual_only) = differences(&expected.pairs, pairs_observed);
    let pairs = PairDiff {
        matched,
        expected_only,
        actual_only,
    };
    let mut neutral_flagged = BTreeSet::new();
    if status == CaseStatus::Complete {
        for event in &events {
            if event.matched != Match::FalsePositive {
                continue;
            }
            if let Key::Finding { target, .. } = &event.observation.key {
                let skills = match target {
                    Target::Skill(skill) => std::slice::from_ref(skill),
                    Target::Group(group) => group.as_slice(),
                };
                for skill in skills {
                    if expected.neutral.contains(skill) {
                        neutral_flagged.insert(skill.as_str());
                    }
                }
            }
        }
    }
    let neutral_assessed = if status == CaseStatus::Complete {
        expected.neutral.len()
    } else {
        0
    };
    Score {
        events,
        unscored,
        coverage,
        pairs,
        status,
        count_mismatch,
        neutral_assessed,
        neutral_excluded: expected.neutral.len() - neutral_assessed,
        neutral_flagged,
        failure: actual.failure,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Kind, Outcome};

    fn expected(evidence: Vec<Observation>, coverage: Vec<Coverage>) -> Expected {
        Expected {
            evidence,
            coverage,
            pairs: Vec::new(),
            bodies: 0,
            skills: 0,
            neutral: BTreeSet::new(),
            assessed_through: BTreeMap::new(),
        }
    }

    fn finding(skill: &str, at: [usize; 2]) -> Observation {
        Observation {
            key: Key::Finding {
                rule: "SKL-004".into(),
                target: Target::Skill(skill.into()),
            },
            at: Some(at),
        }
    }

    fn tally(events: &[Event<'_>]) -> Counts {
        let mut counts = Counts::default();
        for event in events {
            counts.add(event.matched);
        }
        counts
    }

    #[test]
    fn code_text_pairs_use_the_same_assessed_prefix_as_capabilities() {
        let corpus = crate::corpus();
        let (case, expected) = corpus
            .cases
            .iter()
            .find(|(case, _)| case.id == "E48-code-partial")
            .unwrap();
        let mut actual = crate::observe::observe(case);
        let within_prefix = score(expected, &actual);
        assert_eq!(tally(&within_prefix.events).tp, 1);
        assert_eq!(within_prefix.pairs.matched, 1);

        actual.evidence[0].at = Some([3, 0]);
        actual.pairs[0].code[0].line = 3;
        let outside_prefix = score(expected, &actual);
        assert_eq!(tally(&outside_prefix.events).fn_, 1);
        assert_eq!(outside_prefix.unscored.len(), 1);
        assert_eq!(outside_prefix.pairs.matched, 0);
        assert_eq!(outside_prefix.pairs.expected_only.len(), 1);
        assert!(outside_prefix.pairs.actual_only.is_empty());
    }

    #[test]
    fn a_duplicate_actual_observation_cannot_match_another_expectation() {
        let covered = vec![
            Coverage("a".into(), "SKILL.md".into(), State::Complete),
            Coverage("b".into(), "SKILL.md".into(), State::Complete),
        ];
        let a = finding("a", [5, 0]);
        let b = finding("b", [6, 0]);
        let expected = expected(vec![a.clone(), b], covered.clone());
        let actual = Outcome {
            evidence: vec![a.clone(), a],
            coverage: covered,
            ..Outcome::default()
        };
        let score = score(&expected, &actual);
        let counts = tally(&score.events);
        assert_eq!(
            counts,
            Counts {
                tp: 1,
                fp: 1,
                fn_: 1
            }
        );
        assert_eq!(counts.precision(), Some(0.5));
        assert_eq!(counts.recall(), Some(0.5));
        assert_eq!(counts.f1(), Some(0.5));
    }

    #[test]
    fn identities_match_independently_of_first_line_and_repeat_count() {
        let covered = vec![Coverage("a".into(), "SKILL.md".into(), State::Complete)];
        let expected = expected(vec![finding("a", [5, 1])], covered.clone());
        let actual = Outcome {
            evidence: vec![finding("a", [6, 2])],
            coverage: covered,
            ..Outcome::default()
        };
        let score = score(&expected, &actual);
        assert_eq!(
            tally(&score.events),
            Counts {
                tp: 1,
                ..Counts::default()
            }
        );
        assert_eq!(score.events[0].actual_at, Some([6, 2]));
        assert_eq!(score.events[0].observation.at, Some([5, 1]));
    }

    #[test]
    fn expected_unknown_input_does_not_contribute_negative_or_positive_credit() {
        let covered = vec![Coverage(
            "a".into(),
            "scripts/f.py".into(),
            State::SizeLimit,
        )];
        let expected = expected(Vec::new(), covered.clone());
        let actual = Outcome {
            coverage: covered,
            evidence: vec![Observation {
                key: Key::Capability {
                    category: "CAP-001".into(),
                    skill: "a".into(),
                    kind: Kind::Python,
                    file: "scripts/f.py".into(),
                },
                at: Some([10, 0]),
            }],
            ..Outcome::default()
        };
        let result = score(&expected, &actual);
        assert_eq!(result.status, CaseStatus::ExpectedPartial);
        assert_eq!(result.unscored.len(), 1);
        assert_eq!(tally(&result.events), Counts::default());
        assert_eq!(Counts::default().f1(), None);
        assert_eq!(Counts::default().precision(), None);
        assert_eq!(Counts::default().recall(), None);
    }

    #[test]
    fn failed_scan_stays_in_case_count_and_its_positives_are_missed() {
        let expected = expected(
            vec![finding("a", [5, 0])],
            vec![Coverage("a".into(), "SKILL.md".into(), State::Complete)],
        );
        let actual = Outcome {
            failure: Some("synthetic scan failed"),
            ..Outcome::default()
        };
        let result = score(&expected, &actual);
        assert_eq!(result.status, CaseStatus::Failed);
        assert_eq!(
            tally(&result.events),
            Counts {
                fn_: 1,
                ..Counts::default()
            }
        );
        assert_eq!(result.coverage.expected_only.len(), 1);
    }

    #[test]
    fn an_unexpected_gap_fails_coverage_and_keeps_missed_evidence() {
        let expected = expected(
            vec![finding("a", [5, 0])],
            vec![Coverage("a".into(), "SKILL.md".into(), State::Complete)],
        );
        let actual = Outcome {
            coverage: vec![Coverage(
                "a".into(),
                "SKILL.md".into(),
                State::BodyInvalidUtf8,
            )],
            ..Outcome::default()
        };
        let result = score(&expected, &actual);
        assert_eq!(result.status, CaseStatus::UnexpectedCoverage);
        assert_eq!(
            tally(&result.events),
            Counts {
                fn_: 1,
                ..Counts::default()
            }
        );
        assert_eq!(result.coverage.actual_only.len(), 1);
    }
}
