use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Instruction,
    ShellExample,
    Python,
    Shell,
}

impl Kind {
    pub const ALL: [Self; 4] = [
        Self::Instruction,
        Self::ShellExample,
        Self::Python,
        Self::Shell,
    ];

    pub fn code(self) -> bool {
        matches!(self, Self::Python | Self::Shell)
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Target {
    Skill(String),
    Group(Vec<String>),
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Key {
    Finding {
        rule: String,
        target: Target,
    },
    Capability {
        category: String,
        skill: String,
        kind: Kind,
        file: String,
    },
}

impl Key {
    pub fn id(&self) -> &str {
        match self {
            Self::Finding { rule, .. } => rule,
            Self::Capability { category, .. } => category,
        }
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Observation {
    pub key: Key,
    pub at: Option<[usize; 2]>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Complete,
    SharedLink,
    UnverifiedLink,
    BodyUnclosed,
    BodyInvalidUtf8,
    ManifestUnreadable,
    ManifestUnavailable,
    SizeLimit,
    Unsupported,
    ScopeExcluded,
    Encoding,
    Binary,
    SyntaxPartial,
    AnalyzerLimit,
    OtherGap,
}

impl State {
    pub fn gap(self) -> bool {
        !matches!(
            self,
            Self::Complete | Self::SharedLink | Self::ScopeExcluded
        )
    }

    pub fn admits(self, through: Option<usize>, line: Option<usize>) -> bool {
        self == Self::Complete
            || (self == Self::SyntaxPartial
                && through.zip(line).is_some_and(|(end, line)| line <= end))
    }
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
pub struct Coverage(pub String, pub String, pub State);

pub type CoverageIndex<'a> = BTreeMap<(&'a str, &'a str), State>;

pub fn coverage_state(coverage: &CoverageIndex<'_>, skill: &str, file: &str) -> State {
    coverage
        .get(&(skill, file))
        .copied()
        .unwrap_or(State::OtherGap)
}

pub fn group_is_assessable(group: &[String], coverage: &CoverageIndex<'_>) -> bool {
    // Two reviewed bodies can establish a difference even when another body is unavailable.
    group
        .iter()
        .filter(|skill| coverage_state(coverage, skill, "SKILL.md") == State::Complete)
        .take(2)
        .count()
        == 2
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum TextState {
    Unknown,
    Absent,
    ExampleOnly,
    Direct,
    DirectAndExample,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Pair {
    pub skill: String,
    pub category: String,
    pub text: TextState,
}

#[derive(Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct CodeLocation {
    pub file: String,
    pub line: usize,
}

#[derive(Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ObservedPair {
    pub pair: Pair,
    pub code: Vec<CodeLocation>,
}

#[derive(Default, Debug, Eq, PartialEq)]
pub struct Outcome {
    pub evidence: Vec<Observation>,
    pub coverage: Vec<Coverage>,
    pub pairs: Vec<ObservedPair>,
    pub bodies: usize,
    pub skills: usize,
    pub failure: Option<&'static str>,
}

pub struct Expected {
    pub evidence: Vec<Observation>,
    pub coverage: Vec<Coverage>,
    pub pairs: Vec<Pair>,
    pub bodies: usize,
    pub skills: usize,
    pub neutral: BTreeSet<String>,
    pub assessed_through: BTreeMap<(String, String), usize>,
}
