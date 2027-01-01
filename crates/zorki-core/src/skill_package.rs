mod outside;
mod report;

pub use outside::{OutsideCode, OutsideEntry, OutsideKind};
pub use report::{CapabilitySources, PackageReport, PackageReview, PackageSummary, ScriptEntry};

use crate::analysis::{SCRIPT_EVIDENCE_VERSION, ScriptPlan};
use crate::base::{InputIssue, Language, may_be_code};
use crate::coverage::{InspectionOutcome, InspectionReason, Problem};
use crate::evidence::ScriptReview;

/// Version of script evidence extraction, independent of the manifest ruleset.
pub const ANALYZER: &str = SCRIPT_EVIDENCE_VERSION;

/// Display label for a script entry whose original name is unavailable.
pub const UNAVAILABLE_SCRIPT_LABEL: &str = "scripts/(unavailable name)";

/// Outcome of one direct entry in a Skill's scripts directory.
#[derive(Debug, Eq, PartialEq, Clone)]
pub enum ScriptOutcome {
    /// Bounded static analysis took place.
    Inspected(ScriptReview),
    /// Its extension identifies a resource outside the analyzer's scope.
    Unsupported,
    /// It can contain code and has no analyzer.
    UnanalyzedCode,
    /// It was a nested directory outside the analyzer's scope.
    Nested,
    /// A supported or unsafe entry could not be inspected.
    Skipped(Problem),
}

impl ScriptOutcome {
    /// Classify an unread file by name when no supported language applies.
    pub fn without_analyzer(name: &str) -> Self {
        if may_be_code(name) {
            Self::UnanalyzedCode
        } else {
            Self::Unsupported
        }
    }

    /// Whether this entry leaves possible code outside the inspection.
    pub const fn limits_code_coverage(&self) -> bool {
        matches!(self, Self::UnanalyzedCode | Self::Nested)
    }

    pub(crate) fn inspection_outcome(&self) -> InspectionOutcome {
        use InspectionOutcome as Outcome;
        use InspectionReason as Reason;

        match self {
            Self::Inspected(review) => review.problem.map_or(Outcome::Completed, |problem| {
                Outcome::Partial(Reason::Script(problem))
            }),
            Self::Skipped(problem) => Reason::Script(*problem).incomplete(),
            Self::Unsupported => Outcome::OutOfScope(Reason::UnsupportedScript),
            Self::UnanalyzedCode => Outcome::OutOfScope(Reason::UnanalyzedCode),
            Self::Nested => Outcome::OutOfScope(Reason::NestedScriptDirectory),
        }
    }

    /// A reason this script was skipped or only partially parsed.
    pub const fn problem(&self) -> Option<Problem> {
        match self {
            Self::Inspected(review) => review.problem,
            Self::Skipped(problem) => Some(*problem),
            Self::Unsupported | Self::UnanalyzedCode | Self::Nested => None,
        }
    }
}

/// Package-relative label and outcome of a direct script directory entry.
#[derive(Debug, Eq, PartialEq)]
pub struct Script {
    /// Exact relative path supplied by the collector, or empty for an unnamed entry.
    pub path: String,
    /// Inspection outcome.
    pub outcome: ScriptOutcome,
}

impl Script {
    /// Record a skipped entry whose name is unavailable.
    pub fn unavailable_name() -> Self {
        Self {
            path: String::new(),
            outcome: ScriptOutcome::Skipped(Problem::UnavailableName),
        }
    }

    /// Exact relative path, if the collector could represent the name.
    pub fn relative_path(&self) -> Option<&str> {
        match self.outcome {
            ScriptOutcome::Skipped(Problem::UnavailableName) => None,
            _ => Some(&self.path),
        }
    }

    /// Relative label for display, with a fallback for unnamed entries.
    pub fn display_label(&self) -> &str {
        self.relative_path().unwrap_or(UNAVAILABLE_SCRIPT_LABEL)
    }
}

/// Outcome of attempting to inspect a Skill's scripts directory.
#[derive(Debug, Eq, PartialEq)]
pub enum PackageFiles<Entry = Script> {
    /// An accessible directory was enumerated.
    Listed(Vec<Entry>),
    /// The optional scripts directory was absent.
    Absent,
    /// The manifest was unavailable for package selection.
    ManifestUnavailable,
    /// The selected directory could not be inspected.
    Skipped(InputIssue),
}

impl<Entry> PackageFiles<Entry> {
    /// The enumerated entries, in collector order.
    pub fn entries(&self) -> &[Entry] {
        match self {
            Self::Listed(files) => files,
            _ => &[],
        }
    }
}

/// Inspect one bounded script without executing it or retaining code.
///
/// # Errors
/// Returns a safe reason when the file is too large or its encoding is unsupported.
pub fn inspect(language: Language, bytes: &[u8]) -> Result<ScriptReview, Problem> {
    ScriptPlan::new(language).inspect(bytes)
}
