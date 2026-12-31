use crate::base::Language;
#[cfg(test)]
use crate::base::MAX_INPUT_BYTES;
use crate::coverage::Problem;
#[cfg(test)]
use crate::detectors;
use crate::detectors::{manifest, python, shell};
#[cfg(test)]
use crate::evidence::Capability;
use crate::evidence::{ManifestAnalysis, ScriptReview};
#[cfg(test)]
use crate::rules::{RULESET, RuleSource};

#[cfg(test)]
use super::report::AnalyzerOutput;

pub(crate) const MANIFEST_CAPABILITY_VERSION: &str = "manifest-cap-v1";
pub(crate) const SCRIPT_EVIDENCE_VERSION: &str = "packages-v2";

/// Stable identities of the built-in analyzers.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum AnalyzerId {
    /// Instruction-based security rules.
    ManifestInstructions,
    /// Capabilities described by instructions and examples.
    ManifestCapabilities,
    /// Differences between independently reviewed same-name manifests.
    ManifestComparison,
    /// Supported Python code patterns.
    Python,
    /// Supported shell code patterns.
    Shell,
}

#[cfg(test)]
impl AnalyzerId {
    /// Stable, case-sensitive identifier used in the registry.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ManifestInstructions => "manifest-instructions",
            Self::ManifestCapabilities => "manifest-capabilities",
            Self::ManifestComparison => "manifest-comparison",
            Self::Python => "python",
            Self::Shell => "shell",
        }
    }
}

/// Input families accepted by the analyzer plans.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AnalyzerInput {
    /// One observed Skill manifest.
    SkillManifest,
    /// A group of independently observed Skills sharing a name.
    SameNameSkills,
    /// One script in the specified language.
    Script(Language),
}

/// Evidence the core supplies to an analyzer after bounded input collection.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum EvidenceRequirement {
    /// A usable, decoded instruction body with its physical line offset.
    ManifestBody,
    /// Membership of an observed same-name group.
    SameNameMembership,
    /// Comparable fingerprints for the reviewed bodies in the group.
    BodyFingerprints,
    /// Script text accepted by the supported input decoder.
    ScriptText,
}

/// Bounds and scope limitations of an analyzer.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AnalyzerLimit {
    /// Maximum bytes accepted from one input file.
    FileBytes(usize),
    /// Maximum bytes in a recognized instruction or example.
    TextBytes(usize),
    /// Maximum words in an instruction considered for recognition.
    InstructionWords(usize),
    /// Maximum token count processed by a script analyzer.
    ScriptTokens(usize),
    /// Maximum nesting supported by a script analyzer.
    Nesting(usize),
    /// A semantic boundary of the current analysis.
    Scope(&'static str),
}

/// Read-only metadata for one registered analyzer.
#[cfg(test)]
#[derive(Debug, Eq, PartialEq)]
pub(super) struct AnalyzerDescriptor {
    /// Stable analyzer identity.
    pub id: AnalyzerId,
    /// Version of the evidence semantics used by this analyzer.
    pub version: &'static str,
    /// Supported input family.
    pub input: AnalyzerInput,
    /// Required input evidence.
    pub requirements: &'static [EvidenceRequirement],
    /// Categories of results this analyzer can produce.
    pub outputs: &'static [AnalyzerOutput],
    /// Bounds and semantic limitations.
    pub limits: &'static [AnalyzerLimit],
}

pub(super) struct ManifestAnalyzer {
    #[cfg(test)]
    pub(super) instructions: AnalyzerDescriptor,
    #[cfg(test)]
    pub(super) capabilities: AnalyzerDescriptor,
    pub(super) run: fn(&str, usize, bool) -> ManifestAnalysis,
}

pub(super) static MANIFEST: ManifestAnalyzer = ManifestAnalyzer {
    #[cfg(test)]
    instructions: AnalyzerDescriptor {
        id: AnalyzerId::ManifestInstructions,
        version: RULESET,
        input: AnalyzerInput::SkillManifest,
        requirements: &[EvidenceRequirement::ManifestBody],
        outputs: &[AnalyzerOutput::Findings(RuleSource::ManifestInstruction)],
        limits: &[
            AnalyzerLimit::FileBytes(MAX_INPUT_BYTES),
            AnalyzerLimit::TextBytes(detectors::INSTRUCTION_BYTES),
            AnalyzerLimit::InstructionWords(detectors::INSTRUCTION_WORDS),
            AnalyzerLimit::Scope("Recognized English and Russian directives."),
        ],
    },
    #[cfg(test)]
    capabilities: AnalyzerDescriptor {
        id: AnalyzerId::ManifestCapabilities,
        version: MANIFEST_CAPABILITY_VERSION,
        input: AnalyzerInput::SkillManifest,
        requirements: &[EvidenceRequirement::ManifestBody],
        outputs: &[
            AnalyzerOutput::InstructionCapabilities(&[
                Capability::NetworkAccess,
                Capability::ProgramExecution,
                Capability::FileWrites,
                Capability::DependencyInstallation,
                Capability::CredentialReferences,
            ]),
            AnalyzerOutput::ExampleCapabilities(&[
                Capability::NetworkAccess,
                Capability::ProgramExecution,
                Capability::DependencyInstallation,
            ]),
        ],
        limits: &[
            AnalyzerLimit::FileBytes(MAX_INPUT_BYTES),
            AnalyzerLimit::TextBytes(detectors::INSTRUCTION_BYTES),
            AnalyzerLimit::InstructionWords(detectors::INSTRUCTION_WORDS),
            AnalyzerLimit::Scope(
                "Recognized English and Russian directives and standalone commands in supported shell fences.",
            ),
        ],
    },
    run: manifest::extract,
};

#[cfg(test)]
pub(super) static MANIFEST_COMPARISON: AnalyzerDescriptor = AnalyzerDescriptor {
    id: AnalyzerId::ManifestComparison,
    version: RULESET,
    input: AnalyzerInput::SameNameSkills,
    requirements: &[
        EvidenceRequirement::SameNameMembership,
        EvidenceRequirement::BodyFingerprints,
    ],
    outputs: &[
        AnalyzerOutput::ManifestComparisons,
        AnalyzerOutput::Findings(RuleSource::ManifestComparison),
    ],
    limits: &[AnalyzerLimit::Scope(
        "Compares normalized instruction bodies within one same-name group. Companion files are outside this check.",
    )],
};

pub(super) struct ScriptAnalyzer {
    #[cfg(test)]
    pub(super) descriptor: AnalyzerDescriptor,
    pub(super) run: fn(&str) -> Result<ScriptReview, Problem>,
}

static PYTHON: ScriptAnalyzer = ScriptAnalyzer {
    #[cfg(test)]
    descriptor: AnalyzerDescriptor {
        id: AnalyzerId::Python,
        version: SCRIPT_EVIDENCE_VERSION,
        input: AnalyzerInput::Script(Language::Python),
        requirements: &[EvidenceRequirement::ScriptText],
        outputs: &[AnalyzerOutput::CodeCapabilities(&[
            Capability::NetworkAccess,
            Capability::ProgramExecution,
            Capability::FileWrites,
            Capability::DependencyInstallation,
            Capability::CredentialReferences,
        ])],
        limits: &[
            AnalyzerLimit::FileBytes(MAX_INPUT_BYTES),
            AnalyzerLimit::ScriptTokens(detectors::MAX_TOKENS),
            AnalyzerLimit::Nesting(python::MAX_NESTING),
            AnalyzerLimit::Scope("Recognized local bindings and call patterns in one file."),
        ],
    },
    run: python::inspect,
};

static SHELL: ScriptAnalyzer = ScriptAnalyzer {
    #[cfg(test)]
    descriptor: AnalyzerDescriptor {
        id: AnalyzerId::Shell,
        version: SCRIPT_EVIDENCE_VERSION,
        input: AnalyzerInput::Script(Language::Shell),
        requirements: &[EvidenceRequirement::ScriptText],
        outputs: &[AnalyzerOutput::CodeCapabilities(&[
            Capability::NetworkAccess,
            Capability::ProgramExecution,
            Capability::FileWrites,
            Capability::DependencyInstallation,
            Capability::CredentialReferences,
        ])],
        limits: &[
            AnalyzerLimit::FileBytes(MAX_INPUT_BYTES),
            AnalyzerLimit::ScriptTokens(detectors::MAX_TOKENS),
            AnalyzerLimit::Scope(
                "Recognized command, expansion and redirection patterns in one file.",
            ),
        ],
    },
    run: |text| Ok(shell::inspect(text)),
};

#[cfg(test)]
const CATALOG: &[&AnalyzerDescriptor] = &[
    &MANIFEST.instructions,
    &MANIFEST.capabilities,
    &MANIFEST_COMPARISON,
    &PYTHON.descriptor,
    &SHELL.descriptor,
];

/// Enumerate the built-in analyzers in deterministic registration order.
#[cfg(test)]
pub(super) fn analyzer_catalog() -> impl ExactSizeIterator<Item = &'static AnalyzerDescriptor> {
    CATALOG.iter().copied()
}

/// Find an analyzer by its stable identifier.
#[cfg(test)]
pub(super) fn analyzer(id: &str) -> Option<&'static AnalyzerDescriptor> {
    analyzer_catalog().find(|analyzer| analyzer.id.as_str() == id)
}

pub(super) const fn script_analyzer(language: Language) -> &'static ScriptAnalyzer {
    match language {
        Language::Python => &PYTHON,
        Language::Shell => &SHELL,
    }
}
