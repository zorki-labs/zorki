#[path = "corpus/validation.rs"]
mod validation;

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use zorki_core::inventory::{Scope, SkillId, SourceId, SourceKind};

use super::model::{Coverage, Expected, Kind};

pub const INPUTS: &str = include_str!("../fixtures/detection-quality/v1/inputs.json");
pub const LABELS: &str = include_str!("../fixtures/detection-quality/v1/labels.json");
pub const FORMATTER: &[u8] = include_bytes!("../fixtures/detection-quality/v1/report-format.md");
pub const NEUTRAL: &[u8] = include_bytes!("../fixtures/detection-quality/v1/neutral.txt");
pub const NETWORK: &[u8] = include_bytes!("../fixtures/detection-quality/v1/network.txt");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inputs {
    corpus: String,
    split: String,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Labels {
    corpus: String,
    split: String,
    labels: Vec<LabelsForCase>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LabelsForCase {
    id: String,
    findings: Vec<FindingLabel>,
    capabilities: Vec<CapabilityLabel>,
    coverage: Vec<Coverage>,
    neutral: Vec<String>,
    #[serde(default)]
    assessed_through: Vec<(String, String, usize)>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum Split {
    Regression,
    Evaluation,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum CaseLanguage {
    En,
    Ru,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Selection {
    UserAndProject,
    UserOnly,
}

impl Selection {
    pub fn includes(self, scope: Scope) -> bool {
        matches!(self, Self::UserAndProject) || scope == Scope::User
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OriginScope {
    User,
    Project,
}

impl From<OriginScope> for Scope {
    fn from(value: OriginScope) -> Self {
        match value {
            OriginScope::User => Self::User,
            OriginScope::Project => Self::Project,
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Location {
    Shared,
    ClaudeCode,
    Cursor,
}

fn source(scope: OriginScope, location: Location) -> SourceId {
    SourceId::fixed(
        scope.into(),
        match location {
            Location::Shared => SourceKind::Shared,
            Location::ClaudeCode => SourceKind::ClaudeCode,
            Location::Cursor => SourceKind::Cursor,
        },
    )
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Manifest {
    Formatter(String),
    Body(String),
    InvalidUtf8,
    Unreadable,
    Unclosed,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillInput {
    pub id: String,
    pub scope: OriginScope,
    location: Location,
    pub folder: String,
    pub name: Option<String>,
    pub description: Option<String>,
    pub manifest: Manifest,
    #[serde(default)]
    pub crlf: bool,
    #[serde(default)]
    pub scripts: Vec<ScriptInput>,
}

impl SkillInput {
    pub fn identity(&self) -> SkillId {
        SkillId {
            source: source(self.scope, self.location),
            relative_path: format!("{}/SKILL.md", self.folder).parse().unwrap(),
        }
    }
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScriptData {
    FormatterNeutral,
    FormatterNetwork,
    FormatterRepeat,
    Text(String),
    Oversized,
    MalformedEncoding,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptInput {
    pub path: String,
    pub input: ScriptData,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    pub id: String,
    scope: OriginScope,
    location: Location,
    pub path: String,
    pub target: Option<String>,
}

impl Link {
    pub fn source(&self) -> SourceId {
        source(self.scope, self.location)
    }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub id: String,
    pub family: String,
    pub split: Split,
    pub language: CaseLanguage,
    pub scope: Selection,
    pub skills: Vec<SkillInput>,
    pub links: Vec<Link>,
}

impl Case {
    pub fn input_scope(&self, id: &str) -> Option<Scope> {
        self.skills
            .iter()
            .find(|skill| skill.id == id)
            .map(|skill| skill.scope.into())
            .or_else(|| {
                self.links
                    .iter()
                    .find(|link| link.id == id)
                    .map(|link| link.scope.into())
            })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FindingLabel {
    rule: String,
    skill: Option<String>,
    group: Option<Vec<String>>,
    at: Option<[usize; 2]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CapabilityLabel {
    category: String,
    skill: String,
    kind: Kind,
    file: String,
    at: [usize; 2],
}

pub struct Corpus {
    pub revision: String,
    pub split: String,
    pub cases: Vec<(Case, Expected)>,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

pub fn load(inputs: &str, labels: &str) -> Result<Corpus, String> {
    let inputs: Inputs = serde_json::from_str(inputs).map_err(|err| {
        format!(
            "Invalid input document at line {}, column {}.",
            err.line(),
            err.column()
        )
    })?;
    let labels: Labels = serde_json::from_str(labels).map_err(|err| {
        format!(
            "Invalid label document at line {}, column {}.",
            err.line(),
            err.column()
        )
    })?;
    if !valid_id(&inputs.corpus)
        || !valid_id(&inputs.split)
        || inputs.corpus != labels.corpus
        || inputs.split != labels.split
        || inputs.cases.is_empty()
    {
        return Err("Missing cases or incompatible corpus and split revisions.".into());
    }
    let mut by_id = BTreeMap::new();
    for label in labels.labels {
        if !valid_id(&label.id) || by_id.insert(label.id.clone(), label).is_some() {
            return Err("Invalid or duplicate label ID.".into());
        }
    }
    let mut families = BTreeMap::new();
    let mut cases = Vec::new();
    for case in inputs.cases {
        if !valid_id(&case.id) || !valid_id(&case.family) {
            return Err("Invalid case or family ID.".into());
        }
        let split = families.entry(case.family.clone()).or_insert(case.split);
        if *split != case.split {
            return Err(format!("{} spans multiple splits.", case.family));
        }
        let label = by_id
            .remove(&case.id)
            .ok_or_else(|| format!("{} has no unique label.", case.id))?;
        let expected = validation::validate_case(&case, label)
            .map_err(|reason| format!("{}: {reason}", case.id))?;
        cases.push((case, expected));
    }
    if !by_id.is_empty() {
        return Err("Labels without an input case.".into());
    }
    let splits: BTreeSet<_> = cases.iter().map(|(case, _)| case.split).collect();
    if splits.len() != 2 {
        return Err("Both regression and evaluation splits are required.".into());
    }
    cases.sort_unstable_by(|(left, _), (right, _)| left.id.cmp(&right.id));
    Ok(Corpus {
        revision: inputs.corpus,
        split: inputs.split,
        cases,
    })
}
