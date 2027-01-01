use std::fmt;

use super::RuleId;

/// Rules produced by inspection of one manifest instruction.
#[derive(Clone, Copy)]
pub(crate) enum InstructionRule {
    ReadCredential,
    SendData,
    RunProgram,
}

impl InstructionRule {
    pub(crate) const ALL: [Self; 3] = [Self::ReadCredential, Self::SendData, Self::RunProgram];

    pub(crate) const fn id(self) -> RuleId {
        match self {
            Self::ReadCredential => RuleId::ReadCredential,
            Self::SendData => RuleId::SendData,
            Self::RunProgram => RuleId::RunProgram,
        }
    }
}

const _: () = {
    let mut index = 0;
    while index < InstructionRule::ALL.len() {
        assert!(
            InstructionRule::ALL[index] as usize == index,
            "Instruction rule order must match the evidence array indices"
        );
        index += 1;
    }
};

/// Security subject of a finding, independent of its input format.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuleCategory {
    /// An instruction to access credentials.
    CredentialAccess,
    /// An instruction to send data outside the local environment.
    ExternalTransfer,
    /// The identity of independently observed copies of a Skill.
    SkillIdentity,
    /// An instruction to execute a script or program.
    ProgramExecution,
}

/// Input evidence from which a security rule can produce a finding.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum RuleSource {
    /// An instruction in the manifest body.
    ManifestInstruction,
    /// A comparison of independently reviewed manifest bodies.
    ManifestComparison,
}

/// Priority for manual review.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Priority {
    /// Review first.
    High,
    /// Review after high-priority findings.
    Medium,
    /// Context for manual review.
    Info,
}

impl fmt::Display for Priority {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.pad(match self {
            Self::High => "HIGH",
            Self::Medium => "MEDIUM",
            Self::Info => "INFO",
        })
    }
}

/// Confidence in the observed signal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Confidence {
    /// A narrow textual pattern matched.
    Medium,
    /// The comparison observed different bodies.
    High,
}

impl fmt::Display for Confidence {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Medium => "medium",
            Self::High => "high",
        })
    }
}

/// A built-in rule and its fixed explanations.
#[derive(Debug, Eq, PartialEq)]
pub struct Rule {
    /// Stable identifier.
    pub id: RuleId,
    /// Short human-facing observation label.
    pub title: &'static str,
    /// Security subject of the observation.
    pub category: RuleCategory,
    /// Order for manual review.
    pub priority: Priority,
    /// Strength of the observed signal.
    pub confidence: Confidence,
    /// Description of what was observed.
    pub basis: &'static str,
    /// What cannot be inferred.
    pub limitation: &'static str,
    /// Suggested manual verification.
    pub recommendation: &'static str,
    /// Input evidence supported by this rule.
    pub sources: &'static [RuleSource],
}
