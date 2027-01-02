use zorki_core::coverage::{Problem, SkipReason};
use zorki_core::inventory::InputIssue;
use zorki_core::skill_package::{PackageFiles, ScriptOutcome};
use zorki_core::skill_review::ReviewReport;

#[derive(Clone, Copy)]
pub(super) enum GapReason {
    MissingInput,
    SkippedLink,
    UnsafeEntry,
    UnavailableInput,
    InputLimit,
    InvalidManifest,
    ManifestUnavailable,
    ScriptAnalysis,
    ScriptLimit,
    PossibleCode,
    NestedScripts,
    NamesOnly,
    InvalidMcp,
    McpTransport,
}

impl GapReason {
    const ALL: [Self; 14] = [
        Self::MissingInput,
        Self::SkippedLink,
        Self::UnsafeEntry,
        Self::UnavailableInput,
        Self::InputLimit,
        Self::InvalidManifest,
        Self::ManifestUnavailable,
        Self::ScriptAnalysis,
        Self::ScriptLimit,
        Self::PossibleCode,
        Self::NestedScripts,
        Self::NamesOnly,
        Self::InvalidMcp,
        Self::McpTransport,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::MissingInput => "Missing input",
            Self::SkippedLink => "Skipped link",
            Self::UnsafeEntry => "Unsafe entry",
            Self::UnavailableInput => "Unavailable input",
            Self::InputLimit => "Input limit reached",
            Self::InvalidManifest => "Invalid Skill instructions",
            Self::ManifestUnavailable => "Package manifest unavailable",
            Self::ScriptAnalysis => "Incomplete script analysis",
            Self::ScriptLimit => "Script analysis limit reached",
            Self::PossibleCode => "Possible code without analyzer",
            Self::NestedScripts => "Nested script directory",
            Self::NamesOnly => "Possible code listed by name",
            Self::InvalidMcp => "Invalid MCP configuration",
            Self::McpTransport => "Unresolved MCP transport",
        }
    }
}

impl From<InputIssue> for GapReason {
    fn from(issue: InputIssue) -> Self {
        match issue {
            InputIssue::Missing => Self::MissingInput,
            InputIssue::Link => Self::SkippedLink,
            InputIssue::UnsafeEntry => Self::UnsafeEntry,
            InputIssue::FileLimit
            | InputIssue::ByteLimit
            | InputIssue::EntryLimit
            | InputIssue::DepthLimit
            | InputIssue::PathLimit => Self::InputLimit,
            InputIssue::NotChecked
            | InputIssue::Unreadable
            | InputIssue::Unavailable
            | InputIssue::UnstableRead
            | InputIssue::AmbiguousIdentity => Self::UnavailableInput,
        }
    }
}

#[derive(Default)]
pub(crate) struct GapCounts([usize; GapReason::ALL.len()]);

impl GapCounts {
    pub(super) fn from_review(review: &ReviewReport) -> Self {
        let mut counts = Self::default();
        // A manifest prerequisite and the body that needs it are a single gap.
        for gap in review.gaps() {
            counts.add(match gap.reason {
                SkipReason::Input(issue) => issue.into(),
                SkipReason::UnclosedFrontmatter | SkipReason::InvalidUtf8 => {
                    GapReason::InvalidManifest
                }
                SkipReason::NotReviewed | SkipReason::ManifestCapabilitiesNotChecked => {
                    GapReason::ManifestUnavailable
                }
            });
        }
        for package in review
            .packages()
            .into_iter()
            .flat_map(|packages| packages.packages())
        {
            match package.files() {
                // The input-limit gap for this manifest already explains why
                // the scripts directory was not inspected.
                PackageFiles::ManifestUnavailable
                    if package.body_status() == Err(SkipReason::Input(InputIssue::FileLimit)) => {}
                PackageFiles::ManifestUnavailable => counts.add(GapReason::ManifestUnavailable),
                PackageFiles::Skipped(issue) => counts.add((*issue).into()),
                PackageFiles::Listed(_) | PackageFiles::Absent => {}
            }
            for entry in package.script_entries() {
                let reason = match &entry.script().outcome {
                    ScriptOutcome::UnanalyzedCode => GapReason::PossibleCode,
                    ScriptOutcome::Nested => GapReason::NestedScripts,
                    outcome => match outcome.problem() {
                        Some(Problem::Input(issue)) => issue.into(),
                        Some(Problem::UnavailableName) => GapReason::UnsafeEntry,
                        Some(Problem::Budget) => GapReason::ScriptLimit,
                        Some(_) => GapReason::ScriptAnalysis,
                        None => continue,
                    },
                };
                counts.add(reason);
            }
            if let Some(outside) = package.outside() {
                counts.0[GapReason::NamesOnly as usize] += outside.entries().len();
                if let Some(issue) = outside.issue() {
                    counts.add(issue.into());
                }
            }
        }
        counts
    }

    pub(super) fn add(&mut self, reason: GapReason) {
        self.0[reason as usize] += 1;
    }

    pub(crate) fn total(&self) -> usize {
        self.0.iter().sum()
    }

    pub(crate) fn reasons(&self) -> impl Iterator<Item = (&'static str, usize)> + '_ {
        GapReason::ALL
            .into_iter()
            .zip(self.0)
            .filter(|&(_, count)| count != 0)
            .map(|(reason, count)| (reason.label(), count))
    }
}
