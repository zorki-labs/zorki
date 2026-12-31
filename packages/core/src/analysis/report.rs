use crate::evidence::Capability;
use crate::rules::RuleSource;

/// Categories of evidence an analyzer can produce.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AnalyzerOutput {
    /// Findings from the rules registered for this evidence source.
    Findings(RuleSource),
    /// Described capabilities from direct instructions.
    InstructionCapabilities(&'static [Capability]),
    /// Capabilities demonstrated by recognized Markdown examples.
    ExampleCapabilities(&'static [Capability]),
    /// Capabilities observed in supported script syntax.
    CodeCapabilities(&'static [Capability]),
    /// Comparison of independently observed copies of a Skill.
    ManifestComparisons,
}
