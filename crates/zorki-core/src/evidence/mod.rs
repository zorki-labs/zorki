mod manifest;

use std::num::NonZeroUsize;

use crate::base::{ArtifactIdRef, SkillId};
use crate::coverage::{Problem, SkipReason};
use crate::rules::{InstructionRule, RULESET, Rule, RuleId, RuleSource};

pub use crate::base::Language;
pub(crate) use manifest::ManifestAnalysis;

/// A kind of action described by a manifest.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Capability {
    /// Access a network resource.
    NetworkAccess,
    /// Execute a program.
    ProgramExecution,
    /// Create or write a file.
    FileWrites,
    /// Install or update dependencies.
    DependencyInstallation,
    /// Use or read credentials.
    CredentialReferences,
}

impl Capability {
    /// Categories in report order.
    pub const ALL: [Self; 5] = [
        Self::NetworkAccess,
        Self::ProgramExecution,
        Self::FileWrites,
        Self::DependencyInstallation,
        Self::CredentialReferences,
    ];

    /// Stable identifier independent of display text.
    pub const fn id(self) -> &'static str {
        match self {
            Self::NetworkAccess => "CAP-001",
            Self::ProgramExecution => "CAP-002",
            Self::FileWrites => "CAP-003",
            Self::DependencyInstallation => "CAP-004",
            Self::CredentialReferences => "CAP-005",
        }
    }
}

const _: () = {
    let mut index = 0;
    while index < Capability::ALL.len() {
        assert!(
            Capability::ALL[index] as usize == index,
            "Capability report order must match the evidence array indices"
        );
        index += 1;
    }
};

/// How a manifest describes a capability.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum CapabilityEvidence {
    /// Direct instruction in prose.
    Instruction,
    /// A recognized command in a shell example.
    ShellExample,
}

/// Bounded evidence for one category and kind in one manifest.
#[derive(Debug, Eq, PartialEq)]
pub struct CapabilityObservation {
    /// Category of the action described.
    pub capability: Capability,
    /// Manifest containing the evidence.
    pub skill: SkillId,
    /// Direct instruction or code example.
    pub kind: CapabilityEvidence,
    /// First physical line of evidence, starting at one.
    pub line: usize,
    /// Additional matching lines of this kind.
    pub additional_lines: usize,
}

/// References to the inputs that supported a finding.
#[derive(Debug, Eq, PartialEq)]
pub enum Evidence {
    /// An instruction pattern and its bounded line summary.
    Instruction {
        /// Manifest containing the instruction.
        skill: SkillId,
        /// One-based physical line number of the first match.
        line: usize,
        /// Number of other physical lines matching this rule in the manifest.
        additional_lines: usize,
    },
    /// An index into the report's same-name comparisons.
    Comparison(usize),
}

impl Evidence {
    /// Catalog evidence source for this reference.
    pub const fn source(&self) -> RuleSource {
        match self {
            Self::Instruction { .. } => RuleSource::ManifestInstruction,
            Self::Comparison(_) => RuleSource::ManifestComparison,
        }
    }

    pub(crate) fn instruction_location(&self) -> Option<(&SkillId, usize)> {
        match self {
            Self::Instruction { skill, line, .. } => Some((skill, *line)),
            Self::Comparison(_) => None,
        }
    }
}

/// One observation that warrants manual review.
#[derive(Debug, Eq, PartialEq)]
pub struct Finding {
    rule: RuleId,
    /// Declared or fallback display name.
    name: String,
    /// Reference to a manifest line or group of manifests in the report.
    pub(crate) evidence: Evidence,
}

impl Finding {
    pub(crate) fn instruction(
        rule: InstructionRule,
        name: String,
        skill: SkillId,
        line: NonZeroUsize,
        additional_lines: usize,
    ) -> Self {
        Self {
            rule: rule.id(),
            name,
            evidence: Evidence::Instruction {
                skill,
                line: line.get(),
                additional_lines,
            },
        }
    }

    pub(crate) fn same_name(name: String, comparison: usize) -> Self {
        Self {
            rule: RuleId::SameName,
            name,
            evidence: Evidence::Comparison(comparison),
        }
    }

    /// Declared or fallback display name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Reference to a manifest line or group of manifests in the report.
    pub const fn evidence(&self) -> &Evidence {
        &self.evidence
    }

    /// Registered rule identity.
    pub const fn rule_id(&self) -> RuleId {
        self.rule
    }

    /// Authoritative rule metadata.
    pub const fn rule(&self) -> &'static Rule {
        self.rule.definition()
    }

    /// Version of the ruleset that produced the finding.
    pub const fn ruleset(&self) -> &'static str {
        RULESET
    }

    /// Manifest containing the instruction, when this finding has one file.
    pub fn artifact(&self) -> Option<ArtifactIdRef<'_>> {
        self.evidence
            .instruction_location()
            .map(|(skill, _)| ArtifactIdRef::manifest(skill))
    }
}

/// Current comparison of the observed copies of one name.
#[derive(Debug, Eq, PartialEq)]
pub struct Comparison {
    /// Shared display name.
    pub name: String,
    /// Groups of matching reviewed bodies in first-source order.
    pub variants: Vec<Vec<SkillId>>,
    /// Observed copies whose bodies could not be reviewed.
    pub unknown: Vec<SkillId>,
}

/// Outcome of a same-name comparison.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ComparisonStatus {
    /// At least two reviewed bodies differ.
    Different,
    /// All observed copies were reviewed and their bodies match.
    Matching,
    /// There is insufficient evidence to compare all observed copies.
    Unknown,
}

impl Comparison {
    /// Classify the observed copies without guessing which would be used.
    pub fn status(&self) -> ComparisonStatus {
        match self.variants.as_slice() {
            [copies] if copies.len() > 1 && self.unknown.is_empty() => ComparisonStatus::Matching,
            [_, _, ..] => ComparisonStatus::Different,
            _ => ComparisonStatus::Unknown,
        }
    }
}

/// First physical line and count of further matching lines.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Lines {
    /// First physical line, starting at one.
    pub first: usize,
    /// Number of other distinct matching lines.
    pub additional: usize,
}

/// One category of static code evidence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CodeEvidence {
    /// Shared capability category.
    pub capability: Capability,
    /// Evidence locations summarized per file.
    pub lines: Lines,
}

/// Projected results of inspecting one supported script.
#[derive(Debug, Eq, PartialEq, Clone)]
pub struct ScriptReview {
    /// Analyzer selected for this input.
    pub language: Language,
    /// Observations ordered by capability.
    pub evidence: Vec<CodeEvidence>,
    /// Candidates whose tracked name may have been reassigned, ordered by
    /// capability. Excludes capabilities observed in the same script.
    pub ambiguous: Vec<CodeEvidence>,
    /// Partial analysis after any preceding observations.
    pub problem: Option<Problem>,
}

/// Evidence from the instruction body for one supported capability.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextEvidence {
    /// Manifest capabilities could not be assessed for this reason.
    Unknown(SkipReason),
    /// The reviewed body supplied no matching evidence.
    Absent,
    /// Only a recognized shell example matched.
    ExampleOnly(Lines),
    /// Only a direct instruction matched.
    Direct(Lines),
    /// Both forms matched independently.
    DirectAndExample {
        /// Direct instruction location.
        instruction: Lines,
        /// Shell example location.
        example: Lines,
    },
}

impl TextEvidence {
    /// Whether the body was assessed without a matching direct instruction.
    pub const fn lacks_direct(self) -> bool {
        matches!(self, Self::Absent | Self::ExampleOnly(_))
    }
}

/// Availability of code evidence for one capability.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CodeMatch {
    /// The inspected code supplied at least one observation.
    Observed,
    /// Only calls through names that may have been reassigned matched.
    Ambiguous,
    /// Fully inspected scripts supplied no matching observation.
    Absent,
    /// There was no supported script or other possible code to assess.
    NoSupportedScripts,
    /// Missing coverage prevents classifying the absence.
    Unknown,
}

/// Borrowed evidence that resolves to its exact package-relative script.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CodeLocation<'a> {
    /// Script location relative to its Skill directory.
    pub path: &'a str,
    /// First physical line and additional matching lines.
    pub lines: Lines,
}

/// A capability observed in a direct script, or an ambiguous candidate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CodeObservation<'a> {
    /// Logical file identity, when the entry has an unambiguous relative path.
    pub artifact: Option<ArtifactIdRef<'a>>,
    /// Capability the script matched.
    pub capability: Capability,
    /// First physical line and additional matching lines.
    pub lines: Lines,
}
