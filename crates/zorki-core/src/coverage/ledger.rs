use std::fmt;

use crate::base::{ArtifactIdRef, Format, InputIssue, Language, SkillId, SourceId, is_relative};

use super::{Problem, SkipReason};

/// One independently assessed operation within the requested scope.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum InspectionKind {
    /// Opening a selected project.
    Project,
    /// Checking availability of a Skill source directory.
    SkillDiscovery,
    /// An unresolved entry or a failure to enumerate a source.
    SkillEntry,
    /// Parsing a Skill's frontmatter.
    ManifestMetadata,
    /// Reviewing the instructions in a manifest.
    ManifestBody,
    /// Extracting capabilities from a reviewed body.
    ManifestCapabilities,
    /// Enumerating the direct entries of a package's scripts directory.
    ScriptDirectory,
    /// Static analysis of a script, with its language when known.
    ScriptAnalysis(Option<Language>),
    /// Listing the names of possible code outside a package's scripts directory.
    PackageNames,
    /// Counting scripts without reading their content.
    ScriptCount,
    /// Checking for a references directory.
    ReferencesDirectory,
    /// Checking for an assets directory.
    AssetsDirectory,
    /// Reading the project Skills lock file.
    LockFile,
    /// Assessing a manifest's association with a local lock entry.
    Provenance,
    /// Reading supported MCP declarations from an assistant configuration.
    McpConfiguration,
}

/// Logical target of a check, scoped even when no file identity is available.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InspectionTarget<'a> {
    /// A named file belonging to a Skill.
    Artifact(ArtifactIdRef<'a>),
    /// A Skill source directory or a relative entry within it.
    Source(&'a SourceId, Option<&'a str>),
    /// The project root.
    Project,
    /// A Skill's scripts directory.
    ScriptDirectory(&'a SkillId),
    /// A Skill package outside its scripts directory.
    Package(&'a SkillId),
    /// A direct entry whose name is unavailable or outside the file model.
    UnidentifiedScript(&'a SkillId),
    /// The project lock file.
    LockFile,
    /// The assistant whose MCP configuration was selected.
    McpConfiguration(Format),
}

impl<'a> InspectionTarget<'a> {
    pub(crate) fn source(source: &'a SourceId, path: Option<&'a str>) -> Self {
        Self::Source(source, path.filter(|path| is_relative(path)))
    }
}

/// Allowlisted explanations for incomplete or excluded checks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InspectionReason {
    /// A bounded filesystem operation did not succeed.
    Input(InputIssue),
    /// A manifest body could not be fully analyzed.
    Body(SkipReason),
    /// The declared Skill name could not be read reliably.
    SkillMetadata,
    /// A supported configuration was malformed.
    Configuration,
    /// The lock file was malformed, unsupported, or had omitted entries.
    Lock,
    /// A local origin association could not be verified.
    LockAssociation,
    /// The reviewed link occupies a previously observed Skill directory.
    SkillLink,
    /// The Skill source has no observation in the saved baseline.
    BaselineSourceNotChecked,
    /// The package could not be selected because its manifest was unavailable.
    ManifestUnavailable,
    /// Script analysis was skipped or incomplete.
    Script(Problem),
    /// The previously supported script path is now outside the analyzed scope.
    ScriptScope,
    /// The operation or source was excluded from the selected scope.
    NotRequested,
    /// No local lock file was available for an optional association.
    NoLockFile,
    /// The file type identified a resource outside the supported languages.
    UnsupportedScript,
    /// The entry can contain code and has no analyzer.
    UnanalyzedCode,
    /// The current inspection is limited to direct script entries.
    NestedScriptDirectory,
    /// Possible code outside scripts was identified by name only.
    CodeOutsideScripts,
}

impl InspectionReason {
    pub(crate) fn incomplete(self) -> InspectionOutcome {
        let input = match self {
            Self::Input(issue)
            | Self::Body(SkipReason::Input(issue))
            | Self::Script(Problem::Input(issue)) => Some(issue),
            _ => None,
        };
        match input {
            Some(InputIssue::Unreadable | InputIssue::Unavailable | InputIssue::UnstableRead) => {
                return InspectionOutcome::Failed(self);
            }
            Some(_) => return InspectionOutcome::Skipped(self),
            None => {}
        }
        match self {
            Self::Body(SkipReason::UnclosedFrontmatter)
            | Self::SkillMetadata
            | Self::Configuration
            | Self::Lock => InspectionOutcome::Failed(self),
            _ => InspectionOutcome::Skipped(self),
        }
    }
}

impl fmt::Display for InspectionReason {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Input(issue) => issue.fmt(out),
            Self::Body(issue) => issue.fmt(out),
            Self::SkillMetadata => out.write_str("Invalid Skill metadata"),
            Self::Configuration => out.write_str("Invalid MCP configuration"),
            Self::Lock => out.write_str("Lock evidence is invalid, unsupported, or incomplete"),
            Self::LockAssociation => out.write_str("Lock associations remain unverified"),
            Self::SkillLink => out.write_str("Shared link obscures a previously observed Skill"),
            Self::BaselineSourceNotChecked => {
                out.write_str("Source was not checked in the baseline")
            }
            Self::ManifestUnavailable => out.write_str("Package manifest unavailable"),
            Self::Script(problem) => problem.fmt(out),
            Self::ScriptScope => {
                out.write_str("Previously observed script is outside the current scope")
            }
            Self::NotRequested => out.write_str("Outside the selected inspection scope"),
            Self::NoLockFile => out.write_str("No project lock file"),
            Self::UnsupportedScript => out.write_str("Unsupported script extension"),
            Self::UnanalyzedCode => out.write_str("Possible code without an analyzer"),
            Self::CodeOutsideScripts => out.write_str("Possible code outside scripts/"),
            Self::NestedScriptDirectory => out.write_str("Nested script directory"),
        }
    }
}

/// Terminal state of one check. Incomplete and excluded checks carry a safe reason.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InspectionOutcome {
    /// The operation reached a conclusive result, including confirmed optional absence.
    Completed,
    /// The operation produced limited evidence.
    Partial(InspectionReason),
    /// A requested check could not proceed.
    Skipped(InspectionReason),
    /// A requested check failed during input or analysis.
    Failed(InspectionReason),
    /// The check was outside the requested or supported scope.
    OutOfScope(InspectionReason),
}

impl InspectionOutcome {
    /// Whether this check establishes complete coverage of its own operation.
    pub const fn is_completed(self) -> bool {
        matches!(self, Self::Completed)
    }

    /// Whether this check contributed an incomplete result for requested work.
    pub const fn is_incomplete(self) -> bool {
        matches!(self, Self::Partial(_) | Self::Skipped(_) | Self::Failed(_))
    }

    /// The safe reason for an incomplete or excluded check.
    pub const fn reason(self) -> Option<InspectionReason> {
        match self {
            Self::Completed => None,
            Self::Partial(reason)
            | Self::Skipped(reason)
            | Self::Failed(reason)
            | Self::OutOfScope(reason) => Some(reason),
        }
    }
}

/// Borrowed terminal result. It contains neither source content nor OS diagnostics.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InspectionRecord<'a> {
    /// Artifact or containing scope for this operation.
    pub target: InspectionTarget<'a>,
    /// Operation assessed by this record.
    pub operation: InspectionKind,
    /// Terminal state and any safe reason.
    pub outcome: InspectionOutcome,
}

impl<'a> InspectionRecord<'a> {
    pub(crate) const fn new(
        target: InspectionTarget<'a>,
        operation: InspectionKind,
        outcome: InspectionOutcome,
    ) -> Self {
        Self {
            target,
            operation,
            outcome,
        }
    }
}

/// The capability operation inherits the body prerequisite without changing its target.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ManifestCapabilityCoverage {
    Analyze,
    Disabled,
    OutOfScope,
}

impl ManifestCapabilityCoverage {
    pub(crate) const fn new(enabled: bool, packaged: bool) -> Self {
        if enabled {
            Self::Analyze
        } else if packaged {
            Self::Disabled
        } else {
            Self::OutOfScope
        }
    }

    pub(crate) fn records(self, body: InspectionRecord<'_>) -> [InspectionRecord<'_>; 2] {
        let outcome = match (self, body.outcome) {
            (Self::OutOfScope, _) => InspectionOutcome::OutOfScope(InspectionReason::NotRequested),
            (Self::Analyze, InspectionOutcome::Completed) => InspectionOutcome::Completed,
            (Self::Disabled, InspectionOutcome::Completed) => InspectionOutcome::Skipped(
                InspectionReason::Body(SkipReason::ManifestCapabilitiesNotChecked),
            ),
            (
                _,
                InspectionOutcome::Partial(reason)
                | InspectionOutcome::Skipped(reason)
                | InspectionOutcome::Failed(reason)
                | InspectionOutcome::OutOfScope(reason),
            ) => InspectionOutcome::Skipped(reason),
        };
        [
            body,
            InspectionRecord::new(body.target, InspectionKind::ManifestCapabilities, outcome),
        ]
    }
}
