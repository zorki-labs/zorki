mod ledger;

use std::fmt;

use crate::base::{ArtifactIdRef, InputIssue, SkillId, SourceId};
pub(crate) use ledger::ManifestCapabilityCoverage;
pub use ledger::{
    InspectionKind, InspectionOutcome, InspectionReason, InspectionRecord, InspectionTarget,
};

/// Completeness of the requested review scope.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Coverage {
    /// All applicable inputs were checked within the selected scope.
    Complete,
    /// Supported inputs were checked, and other possible code was left unread.
    Limited,
    /// At least one applicable input was not checked completely.
    Partial,
}

/// Availability of instruction bodies in a review.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BodyCoverage {
    /// No instruction bodies were found and no body inputs were skipped.
    Empty,
    /// No bodies were reviewed and at least one input was unavailable.
    Unavailable,
    /// At least one body was reviewed. Other bodies may still be unavailable.
    Reviewed,
}

/// Reason why an instruction body, location, or part of the analysis was not reviewed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SkipReason {
    /// Failure reported by the bounded input collector.
    Input(InputIssue),
    /// The opening frontmatter delimiter had no matching closing delimiter.
    UnclosedFrontmatter,
    /// The manifest was not valid UTF-8.
    InvalidUtf8,
    /// The manifest was in the inventory without a corresponding review input.
    NotReviewed,
    /// Analysis of manifest capabilities was skipped.
    ManifestCapabilitiesNotChecked,
}

impl fmt::Display for SkipReason {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Input(issue) => issue.fmt(out),
            Self::UnclosedFrontmatter => out.write_str("Unclosed YAML frontmatter"),
            Self::InvalidUtf8 => out.write_str("Manifest is not valid UTF-8"),
            Self::NotReviewed => out.write_str("Instruction body was not provided for review"),
            Self::ManifestCapabilitiesNotChecked => {
                out.write_str("Manifest capabilities were not analyzed")
            }
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum CoverageGapTarget {
    Project,
    Source(SourceId, Option<String>),
    Manifest(SkillId),
}

/// An input omitted from review coverage.
#[derive(Debug, Eq, PartialEq)]
pub struct CoverageGap {
    pub(crate) target: CoverageGapTarget,
    /// Why the input was skipped.
    pub reason: SkipReason,
    pub(crate) operation: InspectionKind,
}

impl CoverageGap {
    /// Source containing the input, when known.
    pub fn source(&self) -> Option<&SourceId> {
        match &self.target {
            CoverageGapTarget::Project => None,
            CoverageGapTarget::Source(source, _) => Some(source),
            CoverageGapTarget::Manifest(skill) => Some(&skill.source),
        }
    }

    /// Relative path within the source, when known.
    pub fn relative_path(&self) -> Option<&str> {
        match &self.target {
            CoverageGapTarget::Project => None,
            CoverageGapTarget::Source(_, path) => path.as_deref(),
            CoverageGapTarget::Manifest(skill) => Some(skill.relative_path.as_str()),
        }
    }

    /// This exception as a typed inspection record.
    pub fn inspection_record(&self) -> InspectionRecord<'_> {
        let target = match &self.target {
            CoverageGapTarget::Project => InspectionTarget::Project,
            CoverageGapTarget::Source(source, path) => {
                InspectionTarget::source(source, path.as_deref())
            }
            CoverageGapTarget::Manifest(skill) => {
                InspectionTarget::Artifact(ArtifactIdRef::manifest(skill))
            }
        };
        InspectionRecord::new(
            target,
            self.operation,
            InspectionReason::Body(self.reason).incomplete(),
        )
    }
}

/// Why a script entry or its contents could not be fully inspected.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Problem {
    /// The bounded file collector could not read this input.
    Input(InputIssue),
    /// The entry name could not be represented as a package-relative path.
    UnavailableName,
    /// The file did not have supported UTF-8 text encoding.
    Encoding,
    /// The file contained binary indicators.
    Binary,
    /// The text cannot be complete, valid source, such as an unclosed string.
    MalformedSyntax,
    /// Analysis stopped at a construct the analyzer does not interpret. The rest
    /// of the text was not checked for errors.
    UnsupportedSyntax,
    /// The analyzer's token or nesting bound was reached.
    Budget,
}

impl fmt::Display for Problem {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Input(issue) => issue.fmt(out),
            Self::UnavailableName => {
                out.write_str("Skipped a script entry whose name is unavailable")
            }
            Self::Encoding => out.write_str("Unsupported or invalid text encoding"),
            Self::Binary => out.write_str("Binary or unsupported control bytes"),
            Self::MalformedSyntax => out.write_str("Malformed or incomplete syntax"),
            Self::UnsupportedSyntax => out.write_str("Unsupported syntax"),
            Self::Budget => out.write_str("Script analysis limit reached"),
        }
    }
}

/// Coverage of supported scripts within a single package.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CodeCoverage {
    /// At least one supported script was inspected and there were no gaps.
    Complete,
    /// No requested check failed, and possible code was left unread.
    Limited,
    /// The selected scope had no supported script and no other possible code.
    NoSupportedScripts,
    /// At least one package input could not be fully inspected.
    Partial,
}
