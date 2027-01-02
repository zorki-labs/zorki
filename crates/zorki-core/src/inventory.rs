mod inspections;
pub(crate) mod lock;
pub(crate) mod metadata;
mod registry;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::base::Format;
use crate::error::AnalysisError;
use crate::model::Report;

pub use crate::base::{
    ArtifactId, ArtifactIdRef, ArtifactKind, InputIssue, InvalidRelativePath, RelativePath, Scope,
    SkillId, SourceId, SourceKind,
};
pub use registry::InputRegistry;

/// A known user-level configuration and the result of reading it.
#[derive(Debug)]
pub struct AssistantConfiguration {
    /// Assistant and configuration format.
    pub format: Format,
    /// Fixed display label for the candidate path.
    pub location: &'static str,
    /// Analysis or a sanitized failure.
    pub result: Result<Report, ConfigurationIssue>,
}

/// A user configuration that could not be analyzed.
#[derive(Debug)]
pub enum ConfigurationIssue {
    /// The file does not exist.
    Missing,
    /// The location could not be determined.
    LocationUnavailable,
    /// A link or non-regular path was skipped.
    UnsafePath,
    /// The file could not be read.
    Read,
    /// The file exceeded the per-file limit.
    TooLarge,
    /// The core rejected the configuration.
    Invalid(AnalysisError),
}

impl fmt::Display for ConfigurationIssue {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => out.write_str("File not found"),
            Self::LocationUnavailable => out.write_str("Configuration location unavailable"),
            Self::UnsafePath => out.write_str("Skipped a link or non-regular configuration path"),
            Self::Read => out.write_str("Could not read the file"),
            Self::TooLarge => out.write_str("File exceeds the 1 MiB limit"),
            Self::Invalid(error) => error.kind.fmt(out),
        }
    }
}

/// Binds a Skill to one manifest read by a particular builder.
#[derive(Debug)]
pub(crate) struct ReviewInput {
    batch: Arc<()>,
    index: usize,
}

impl ReviewInput {
    pub(crate) fn new(batch: &Arc<()>, index: usize) -> Self {
        Self {
            batch: Arc::clone(batch),
            index,
        }
    }

    pub(crate) fn index_for(&self, batch: &Arc<()>) -> Option<usize> {
        Arc::ptr_eq(&self.batch, batch).then_some(self.index)
    }
}

/// A skipped or incompletely inspected entry within a skill location.
#[derive(Debug, Eq, PartialEq)]
pub struct Notice {
    /// Display-safe relative path within the location, when available.
    pub relative_path: Option<String>,
    /// Reason for incomplete coverage.
    pub issue: InputIssue,
    /// Whether the skipped entry could hide a manifest or its declared name.
    pub affects_skill_identity: bool,
}

/// One checked directory and the Skills observed there.
#[derive(Debug)]
pub struct SkillLocation {
    /// Stable source identity.
    pub source: SourceId,
    /// Display-safe label for the directory.
    pub label: String,
    /// Directory availability.
    pub status: Result<(), InputIssue>,
    /// Skills from regular manifests.
    pub skills: Vec<Skill>,
    /// Entries the scanner could not fully inspect.
    pub notices: Vec<Notice>,
}

/// Shallow observations of the optional companion directories.
#[derive(Debug)]
pub struct Resources {
    /// Count of regular files immediately in scripts. An error means unknown.
    pub scripts: Result<usize, InputIssue>,
    /// Whether a regular references directory exists.
    pub references: Result<bool, InputIssue>,
    /// Whether a regular assets directory exists.
    pub assets: Result<bool, InputIssue>,
}

/// A manifest metadata issue. Parser text and manifest bodies are discarded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MetadataIssue {
    /// The file was not read.
    Read(InputIssue),
    /// The document had no YAML frontmatter.
    MissingFrontmatter,
    /// Frontmatter was malformed, unsupported, or exceeded the parsing budget.
    InvalidFrontmatter,
    /// The manifest omitted the name.
    MissingName,
    /// The name failed Agent Skills validation.
    InvalidName,
    /// The declared name and directory differ.
    NameMismatch,
    /// The manifest omitted a nonempty description.
    MissingDescription,
    /// The description had the wrong type or exceeded the format limit.
    InvalidDescription,
    /// The description may contain sensitive or executable text.
    DescriptionOmitted,
}

/// A Skill observed under a fixed source directory.
///
/// The metadata and identity come from the same observation as the reviewed body.
///
/// ```compile_fail,E0616
/// use zorki_core::inventory::{Skill, SkillId};
///
/// fn replace_identity(skill: &mut Skill, other: SkillId) {
///     skill.id = other;
/// }
/// ```
///
/// ```compile_fail,E0616
/// use zorki_core::inventory::Skill;
///
/// fn clear_metadata(skill: &mut Skill) {
///     skill.metadata.clear();
/// }
/// ```
#[derive(Debug)]
pub struct Skill {
    /// Stable source and relative path.
    id: SkillId,
    /// An observed directory name, also used to match lock keys.
    folder: String,
    /// Valid declared name or a directory fallback.
    name: String,
    /// Bounded, plain-text description, when safe to display.
    description: Option<String>,
    /// Metadata or read warnings.
    metadata: Vec<MetadataIssue>,
    /// Shallow companion directory observations.
    resources: Resources,
    /// Local lock-file association, if any.
    origin: Origin,
    pub(crate) review_input: Option<ReviewInput>,
}

impl Skill {
    /// Stable source and relative manifest path.
    pub const fn id(&self) -> &SkillId {
        &self.id
    }

    /// Observed directory name used to match lock keys.
    pub fn folder(&self) -> &str {
        &self.folder
    }

    /// Valid declared name or a directory fallback.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Bounded plain-text description, when safe to display.
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    /// Metadata or read warnings.
    pub fn metadata(&self) -> &[MetadataIssue] {
        &self.metadata
    }

    /// Shallow companion directory observations.
    pub const fn resources(&self) -> &Resources {
        &self.resources
    }

    /// Local lock-file association, if any.
    pub const fn origin(&self) -> &Origin {
        &self.origin
    }

    pub(crate) fn take_selected_metadata(&mut self) -> Vec<MetadataIssue> {
        let mut metadata = std::mem::take(&mut self.metadata);
        // finish_selected also accepts observations with a discovery identity.
        metadata.retain(|issue| *issue != MetadataIssue::NameMismatch);
        metadata
    }

    fn name_unverified(&self) -> bool {
        self.metadata.iter().any(|issue| {
            matches!(
                issue,
                MetadataIssue::Read(_) | MetadataIssue::InvalidFrontmatter
            )
        })
    }
}

/// Evidence about a Skill's origin.
#[derive(Debug, Eq, PartialEq)]
pub enum Origin {
    /// A project lock file cannot establish this user Skill's origin.
    User,
    /// The project lock file was missing or unavailable.
    Unknown,
    /// A readable lock file had no matching entry.
    NoLockEntry,
    /// More than one association was possible.
    Ambiguous,
    /// Incomplete coverage prevents confirming the association.
    Unverified,
    /// An unambiguous entry in the local lock file.
    LockFile(LockEvidence),
}

/// Allowlisted fields from a matching lock entry.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LockEvidence {
    /// Name of the matching lock entry.
    pub entry: String,
    /// A validated owner/repository identifier.
    pub repository: Option<String>,
    /// An abbreviated hexadecimal commit, when present.
    pub commit: Option<String>,
}

/// The observed project lock file.
#[derive(Debug)]
pub enum LockStatus {
    /// The project was outside the requested scope.
    NotChecked,
    /// The file could not be read or was missing.
    Unavailable(InputIssue),
    /// The bytes did not represent a valid lock file.
    Invalid,
    /// The lock file uses a version other than v2.
    UnsupportedVersion,
    /// Valid local entries.
    Read {
        /// Displayable records.
        entries: Vec<LockEntry>,
        /// Entries whose keys could not safely be displayed.
        skipped: usize,
    },
}

/// A sanitized lock entry and its association state.
#[derive(Debug)]
pub struct LockEntry {
    /// Allowlisted evidence from this entry.
    pub evidence: LockEvidence,
    /// Result of matching against observed project Skills.
    pub state: LockMatch,
}

/// How a project lock entry matched the inventory.
#[derive(Debug, Eq, PartialEq)]
pub enum LockMatch {
    /// It matched one Skill and that Skill matched only this entry, with complete identity coverage.
    Matched(SkillId),
    /// Several associations were possible.
    Ambiguous,
    /// No Skill matched in complete project coverage.
    NoSkill,
    /// Incomplete coverage prevented confirming absence or uniqueness.
    Unverified,
}

/// Whether and how a project was selected.
#[derive(Debug, Eq, PartialEq)]
pub enum ProjectScope {
    /// The caller requested only user locations.
    UserOnly,
    /// The working directory was selected.
    WorkingDirectory,
    /// An explicit project root was selected.
    Selected,
    /// The selected root and the user's home are the same directory.
    SameAsHome,
    /// The selected project root could not be opened safely.
    Unavailable(InputIssue),
    /// Project discovery was outside the selected package's scope.
    NotChecked,
}

/// Distinct Skill manifests sharing a display name.
#[derive(Debug, Eq, PartialEq)]
pub struct SameName {
    /// The shared name.
    pub name: String,
    /// The observed Skills, in source and relative-path order.
    pub skills: Vec<SkillId>,
}

impl SameName {
    /// Count distinct source directories containing these manifests.
    pub fn location_count(&self) -> usize {
        self.skills
            .iter()
            .map(|skill| &skill.source)
            .collect::<BTreeSet<_>>()
            .len()
    }
}

/// Complete in-memory discovery result for renderers.
///
/// Lock associations and same-name groups are determined during collection.
///
/// ```compile_fail,E0616
/// use zorki_core::inventory::{Inventory, LockStatus};
///
/// fn replace_lock(inventory: &mut Inventory) {
///     inventory.lock = LockStatus::NotChecked;
/// }
/// ```
#[derive(Debug)]
pub struct Inventory {
    /// Known assistant configuration candidates.
    assistants: Vec<AssistantConfiguration>,
    /// What project scope was checked.
    project: ProjectScope,
    inputs: InputRegistry,
    /// Project lock-file status.
    lock: LockStatus,
    same_names: Vec<SameName>,
}

impl Inventory {
    /// Known assistant configuration candidates.
    pub fn assistants(&self) -> &[AssistantConfiguration] {
        &self.assistants
    }

    /// Whether and how a project was selected.
    pub const fn project(&self) -> &ProjectScope {
        &self.project
    }

    /// Observed project lock file and its associations.
    pub const fn lock(&self) -> &LockStatus {
        &self.lock
    }

    pub(crate) fn into_assistants(self) -> Vec<AssistantConfiguration> {
        self.assistants
    }

    /// Registered Skill inputs grouped by source identity.
    pub const fn inputs(&self) -> &InputRegistry {
        &self.inputs
    }

    /// Observed Skills sharing a name.
    pub fn same_names(&self) -> &[SameName] {
        &self.same_names
    }

    /// Count confirmed regular configuration files, including invalid or oversized files.
    pub fn configuration_count(&self) -> usize {
        self.assistants
            .iter()
            .filter(|candidate| {
                matches!(
                    candidate.result,
                    Ok(_) | Err(ConfigurationIssue::TooLarge | ConfigurationIssue::Invalid(_))
                )
            })
            .count()
    }

    /// Count safely observed Skill manifests.
    pub fn skill_count(&self) -> usize {
        self.inputs
            .groups()
            .iter()
            .map(|location| location.skills.len())
            .sum()
    }

    /// Count declared servers across the successfully analyzed configurations.
    pub fn server_count(&self) -> usize {
        self.assistants
            .iter()
            .filter_map(|candidate| candidate.result.as_ref().ok())
            .map(|report| report.after().servers.len())
            .sum()
    }

    /// Whether a checked source could not be fully inspected.
    pub fn partial_coverage(&self) -> bool {
        self.inspection_records().any(|record| {
            record.operation != crate::coverage::InspectionKind::Provenance
                && record.outcome.is_incomplete()
        })
    }
}

/// Inspect the frontmatter of one observed Skill. The manifest bytes are not retained.
pub fn inspect_skill(
    id: SkillId,
    folder: String,
    input: Result<&[u8], InputIssue>,
    resources: Resources,
) -> Skill {
    let manifest = metadata::Manifest::new(input);
    inspect_manifest(
        id,
        folder,
        manifest.as_ref().map_err(|issue| *issue),
        resources,
    )
}

pub(crate) fn inspect_manifest(
    id: SkillId,
    folder: String,
    input: Result<&metadata::Manifest<'_>, InputIssue>,
    resources: Resources,
) -> Skill {
    // The fallback label of an explicitly selected package is not its folder.
    let compare_folder_name = id.source != SourceId::SELECTED_PACKAGE;
    let (name, description, metadata) = metadata::read(&folder, compare_folder_name, input);
    let origin = match id.source.scope {
        Scope::User => Origin::User,
        Scope::Project => Origin::Unknown,
    };
    Skill {
        id,
        folder,
        name,
        description,
        metadata,
        resources,
        origin,
        review_input: None,
    }
}

/// Sort observations, match lock entries, and group equal names without inferring precedence.
pub fn build_inventory(
    assistants: Vec<AssistantConfiguration>,
    project: ProjectScope,
    locations: Vec<SkillLocation>,
    lock_input: Option<Result<&[u8], InputIssue>>,
) -> Inventory {
    let mut inputs = InputRegistry::from_locations(locations);
    let mut names: BTreeMap<String, Vec<SkillId>> = BTreeMap::new();
    for location in inputs.groups() {
        for skill in &location.skills {
            names
                .entry(skill.name.clone())
                .or_default()
                .push(skill.id.clone());
        }
    }
    let same_names = names
        .into_iter()
        .filter(|(_, skills)| skills.len() > 1)
        .map(|(name, skills)| SameName { name, skills })
        .collect();
    let lock = lock::match_entries(lock_input, inputs.groups_mut());
    Inventory {
        assistants,
        project,
        inputs,
        lock,
        same_names,
    }
}
