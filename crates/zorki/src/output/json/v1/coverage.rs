use serde::ser::SerializeSeq as _;
use serde::{Serialize, Serializer};
use zorki_core::coverage::{BodyCoverage, Coverage as CoreCoverage, CoverageGap, SkipReason};
use zorki_core::coverage::{CodeCoverage, Problem};
use zorki_core::inventory::{ArtifactIdRef, InputIssue};
use zorki_core::skill_package::{OutsideKind, PackageFiles, PackageReport, ScriptOutcome};
use zorki_core::skill_review::Inspection;

use super::{MANIFEST, SafePath};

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
                CoreCoverage::Limited => "limited",
                CoreCoverage::Partial => "partial",
            },
            body: match review.body_coverage() {
                BodyCoverage::Empty => "empty",
                BodyCoverage::Unavailable => "unavailable",
                BodyCoverage::Reviewed => "reviewed",
            },
            code: match package.code_coverage() {
                CodeCoverage::Complete => "complete",
                CodeCoverage::Limited => "limited",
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
            let script = entry.script();
            let (state, reason) = match &script.outcome {
                ScriptOutcome::Inspected(review) => match review.problem {
                    Some(problem) => ("incomplete", Reason::from(problem)),
                    None => continue,
                },
                ScriptOutcome::Skipped(problem) => ("skipped", Reason::from(*problem)),
                ScriptOutcome::UnanalyzedCode => ("out_of_scope", Reason::NoAnalyzer),
                ScriptOutcome::Nested => ("out_of_scope", Reason::NestedDirectory),
                ScriptOutcome::Unsupported => continue,
            };
            // A directory has no file identity, but its label follows the same rules.
            let label = script
                .relative_path()
                .and_then(|path| ArtifactIdRef::script(self.package.skill(), path));
            seq.serialize_element(&Gap::Script {
                path: SafePath::script(label),
                state,
                reason,
            })?;
        }
        if let Some(outside) = self.package.outside() {
            for entry in outside.entries() {
                seq.serialize_element(&Gap::Package {
                    path: Some(SafePath::new(Some(entry.relative_path()))),
                    state: "out_of_scope",
                    reason: match entry.kind() {
                        OutsideKind::File => Reason::OutsideScripts,
                        OutsideKind::Link => Reason::Link,
                        OutsideKind::Directory => Reason::NotListed,
                    },
                })?;
            }
            if let Some(issue) = outside.issue() {
                seq.serialize_element(&Gap::Package {
                    path: None,
                    state: "incomplete",
                    reason: Reason::from(issue),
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
        path: SafePath<'a>,
        state: &'static str,
        reason: Reason,
    },
    Package {
        #[serde(flatten)]
        path: Option<SafePath<'a>>,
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
    DepthLimit,
    PathLimit,
    UnclosedFrontmatter,
    InvalidUtf8,
    NotReviewed,
    ManifestCapabilitiesNotChecked,
    ManifestUnavailable,
    UnsupportedEncoding,
    Binary,
    MalformedSyntax,
    UnsupportedSyntax,
    AnalyzerLimit,
    NoAnalyzer,
    NestedDirectory,
    OutsideScripts,
    NotListed,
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
            InputIssue::DepthLimit => Self::DepthLimit,
            InputIssue::PathLimit => Self::PathLimit,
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
            Problem::MalformedSyntax => Self::MalformedSyntax,
            Problem::UnsupportedSyntax => Self::UnsupportedSyntax,
            Problem::Budget => Self::AnalyzerLimit,
        }
    }
}
