use serde::ser::SerializeSeq as _;
use serde::{Serialize, Serializer};
use zorki_core::coverage::{BodyCoverage, Coverage as CoreCoverage, CoverageGap, SkipReason};
use zorki_core::coverage::{CodeCoverage, Problem};
use zorki_core::inventory::InputIssue;
use zorki_core::skill_package::{PackageFiles, PackageReport, ScriptOutcome};
use zorki_core::skill_review::Inspection;

use super::{MANIFEST, ScriptPath};

#[derive(Serialize)]
pub(super) struct Coverage<'a> {
    status: &'static str,
    body: &'static str,
    code: &'static str,
    gaps: Gaps<'a>,
}

impl<'a> From<&'a Inspection> for Coverage<'a> {
    fn from(inspection: &'a Inspection) -> Self {
        let review = inspection.review();
        let package = inspection.package();
        Self {
            status: match review.coverage() {
                CoreCoverage::Complete => "complete",
                CoreCoverage::Partial => "partial",
            },
            body: match review.body_coverage() {
                BodyCoverage::Empty => "empty",
                BodyCoverage::Unavailable => "unavailable",
                BodyCoverage::Reviewed => "reviewed",
            },
            code: match package.code_coverage() {
                CodeCoverage::Complete => "complete",
                CodeCoverage::NoSupportedScripts => "no_supported_scripts",
                CodeCoverage::Partial => "partial",
            },
            gaps: Gaps {
                manifest: review.gaps(),
                package,
            },
        }
    }
}

struct Gaps<'a> {
    manifest: &'a [CoverageGap],
    package: &'a PackageReport,
}

impl Serialize for Gaps<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(None)?;
        for gap in self.manifest {
            seq.serialize_element(&Gap::Manifest {
                path: MANIFEST,
                reason: Reason::from(gap.reason),
            })?;
        }

        let directory_gap = match self.package.files() {
            PackageFiles::ManifestUnavailable => Some(Reason::ManifestUnavailable),
            PackageFiles::Skipped(issue) => Some(Reason::from(*issue)),
            PackageFiles::Listed(_) | PackageFiles::Absent => None,
        };
        if let Some(reason) = directory_gap {
            seq.serialize_element(&Gap::ScriptsDirectory { reason })?;
        }
        for entry in self.package.script_entries() {
            let outcome = &entry.script().outcome;
            if let Some(problem) = outcome.problem() {
                let state = match outcome {
                    ScriptOutcome::Inspected(_) => "incomplete",
                    _ => "skipped",
                };
                seq.serialize_element(&Gap::Script {
                    path: ScriptPath::new(entry.artifact()),
                    state,
                    reason: Reason::from(problem),
                })?;
            }
        }
        seq.end()
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "scope", rename_all = "snake_case")]
enum Gap<'a> {
    Manifest {
        path: &'static str,
        reason: Reason,
    },
    ScriptsDirectory {
        reason: Reason,
    },
    Script {
        #[serde(flatten)]
        path: ScriptPath<'a>,
        state: &'static str,
        reason: Reason,
    },
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Reason {
    NotChecked,
    Missing,
    Link,
    UnsafeEntry,
    Unreadable,
    Unavailable,
    FileLimit,
    ByteLimit,
    EntryLimit,
    UnclosedFrontmatter,
    InvalidUtf8,
    NotReviewed,
    ManifestCapabilitiesNotChecked,
    ManifestUnavailable,
    UnsupportedEncoding,
    Binary,
    Syntax,
    AnalyzerLimit,
}

impl From<InputIssue> for Reason {
    fn from(issue: InputIssue) -> Self {
        match issue {
            InputIssue::NotChecked => Self::NotChecked,
            InputIssue::Missing => Self::Missing,
            InputIssue::Link => Self::Link,
            InputIssue::UnsafeEntry => Self::UnsafeEntry,
            InputIssue::Unreadable | InputIssue::UnstableRead | InputIssue::AmbiguousIdentity => {
                Self::Unreadable
            }
            InputIssue::Unavailable => Self::Unavailable,
            InputIssue::FileLimit => Self::FileLimit,
            InputIssue::ByteLimit => Self::ByteLimit,
            InputIssue::EntryLimit => Self::EntryLimit,
        }
    }
}

impl From<SkipReason> for Reason {
    fn from(reason: SkipReason) -> Self {
        match reason {
            SkipReason::Input(issue) => Self::from(issue),
            SkipReason::UnclosedFrontmatter => Self::UnclosedFrontmatter,
            SkipReason::InvalidUtf8 => Self::InvalidUtf8,
            SkipReason::NotReviewed => Self::NotReviewed,
            SkipReason::ManifestCapabilitiesNotChecked => Self::ManifestCapabilitiesNotChecked,
        }
    }
}

impl From<Problem> for Reason {
    fn from(problem: Problem) -> Self {
        match problem {
            Problem::Input(issue) => Self::from(issue),
            Problem::UnavailableName => Self::UnsafeEntry,
            Problem::Encoding => Self::UnsupportedEncoding,
            Problem::Binary => Self::Binary,
            Problem::Syntax => Self::Syntax,
            Problem::Budget => Self::AnalyzerLimit,
        }
    }
}
