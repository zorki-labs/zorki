use std::hash::Hash;

use crate::base::{InputIssue, Language, MAX_INPUT_BYTES, SkillId};
use crate::coverage::Problem;
use crate::detectors::manifest;
use crate::evidence::{Comparison, ManifestAnalysis, ScriptReview};

#[cfg(test)]
use super::registry::{AnalyzerDescriptor, MANIFEST_COMPARISON};
use super::registry::{MANIFEST, ScriptAnalyzer, script_analyzer};

/// Controls extraction of capabilities declared in a manifest body.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CapabilityMode {
    /// Extract both instructions and examples for supported capabilities.
    #[default]
    Analyze,
    /// Leave manifest capabilities unchecked while still evaluating security rules.
    Skip,
}

/// Built-in work planned for a manifest review.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct ManifestPlan {
    capabilities: CapabilityMode,
}

impl ManifestPlan {
    /// Select manifest work for the requested capability mode.
    pub const fn new(capabilities: CapabilityMode) -> Self {
        Self { capabilities }
    }

    /// Whether the shared manifest pass should extract capabilities.
    pub const fn analyzes_capabilities(self) -> bool {
        matches!(self.capabilities, CapabilityMode::Analyze)
    }

    /// Planned analyzers in registration order. Comparisons apply to same-name groups.
    #[cfg(test)]
    pub(super) fn analyzers(self) -> impl ExactSizeIterator<Item = &'static AnalyzerDescriptor> {
        const FULL: &[&AnalyzerDescriptor] = &[
            &MANIFEST.instructions,
            &MANIFEST.capabilities,
            &MANIFEST_COMPARISON,
        ];
        const FINDINGS: &[&AnalyzerDescriptor] = &[&MANIFEST.instructions, &MANIFEST_COMPARISON];

        let scheduled = if self.analyzes_capabilities() {
            FULL
        } else {
            FINDINGS
        };
        scheduled.iter().copied()
    }

    pub(crate) fn analyze(self, body: &str, first_line: usize) -> ManifestAnalysis {
        (MANIFEST.run)(body, first_line, self.analyzes_capabilities())
    }

    pub(crate) fn compare<K: Eq + Hash>(
        name: &str,
        skills: &[SkillId],
        body_key: impl FnMut(&SkillId) -> Option<K>,
    ) -> Comparison {
        manifest::compare(name, skills, body_key)
    }
}

/// A script inspection resolved to the built-in analyzer for its language.
#[derive(Clone, Copy)]
pub(crate) struct ScriptPlan {
    analyzer: &'static ScriptAnalyzer,
}

impl ScriptPlan {
    /// Select the built-in analyzer for the supplied language.
    pub const fn new(language: Language) -> Self {
        Self {
            analyzer: script_analyzer(language),
        }
    }

    /// Metadata for the selected analyzer.
    #[cfg(test)]
    pub(super) const fn analyzer(self) -> &'static AnalyzerDescriptor {
        &self.analyzer.descriptor
    }

    pub(crate) fn inspect(self, bytes: &[u8]) -> Result<ScriptReview, Problem> {
        let text = script_text(bytes)?;
        (self.analyzer.run)(text)
    }
}

fn script_text(bytes: &[u8]) -> Result<&str, Problem> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(Problem::Input(InputIssue::FileLimit));
    }
    if bytes.starts_with(b"\xff\xfe") || bytes.starts_with(b"\xfe\xff") {
        return Err(Problem::Encoding);
    }
    if bytes
        .iter()
        .enumerate()
        .any(|(index, byte)| *byte == b'\r' && bytes.get(index + 1) != Some(&b'\n'))
    {
        return Err(Problem::Encoding);
    }
    if bytes
        .iter()
        .any(|byte| matches!(byte, 0..=8 | 11 | 14..=31 | 127))
    {
        return Err(Problem::Binary);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| Problem::Encoding)?;
    Ok(text.strip_prefix('\u{feff}').unwrap_or(text))
}
