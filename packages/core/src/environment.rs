mod compare;
mod inspections;
mod package;
mod scope_key;
mod session;
mod storage;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::base::{Fingerprint, Format, InputIssue, Scope, SkillId, SourceId, bounded};
use crate::coverage::{CoverageGapTarget, InspectionKind, ManifestCapabilityCoverage};
use crate::evidence::Evidence;
use crate::inventory::{
    ConfigurationIssue, Inventory, LockEvidence, LockMatch, LockStatus, MetadataIssue, Origin,
    ProjectScope,
};
use crate::model::Server;
use crate::skill_review::{ReviewBuilder, ReviewedLink};

pub use crate::base::Salt;
use crate::coverage::InspectionReason as Reason;
pub use compare::{Change, Changes, FindingDelta, McpChange, McpSetting, SkillChange, SkillField};
pub use inspections::{Area, Gap};
pub use package::{
    CapabilityChange, CapabilitySource, CapturedScript, PackageCapture, PackageChange,
    PackageChanges, ScriptChange,
};
use package::{PackageEvidence, PackageObservation};
pub use scope_key::ScopeKey;
pub use session::BaselineSession;
pub use storage::{Baseline, BaselineError, BaselineProfile, MAX_BASELINE_BYTES};

/// Version of normalization, fingerprint domains and persistent projections.
pub const NORMALIZATION: u16 = 2;

/// Availability recorded for each checked source.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Presence {
    /// A supported source was present and read.
    Present,
    /// An optional source was absent.
    Absent,
    /// The source was outside the requested checks.
    NotChecked,
    /// The source could not be verified in this collection.
    Unknown,
}

impl fmt::Display for Presence {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Present => "present",
            Self::Absent => "absent",
            Self::NotChecked => "not checked",
            Self::Unknown => "unknown",
        })
    }
}

/// Stable finding identity independent of physical line positions.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum FindingTarget {
    /// One manifest instruction.
    Skill(SkillId),
    /// A group identified by name and its sorted participant identities.
    SameName {
        /// Shared display name.
        name: String,
        /// Manifests in the group.
        #[serde(deserialize_with = "bounded::vector::<_, _, 4096>")]
        members: Vec<SkillId>,
    },
}

impl FindingTarget {
    fn source(&self) -> crate::rules::RuleSource {
        use crate::rules::RuleSource;

        match self {
            Self::Skill(_) => RuleSource::ManifestInstruction,
            Self::SameName { .. } => RuleSource::ManifestComparison,
        }
    }
}

/// Stable identity of a finding within one ruleset.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FindingKey {
    /// Rule identifier.
    pub rule: String,
    /// Manifest or group.
    pub target: FindingTarget,
}

/// Allowlisted state of one Skill.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SkillState {
    /// Stable source and relative path.
    pub id: SkillId,
    /// Valid declared name, when one was available.
    pub declared_name: Option<String>,
    /// Matched local lock evidence, when available.
    pub origin: Option<LockEvidence>,
    origin_absent: bool,
    body: Option<Fingerprint>,
}

impl SkillState {
    fn folder(&self) -> &str {
        self.id
            .directory()
            .and_then(|path| path.rsplit('/').next())
            .unwrap_or_default()
    }

    fn for_comparison(&self, origin_covered: bool) -> Cow<'_, Self> {
        if origin_covered || (self.origin.is_none() && !self.origin_absent) {
            return Cow::Borrowed(self);
        }
        Cow::Owned(Self {
            id: self.id.clone(),
            declared_name: self.declared_name.clone(),
            origin: None,
            origin_absent: false,
            body: self.body,
        })
    }

    /// Display name, using the relative directory as a fallback.
    pub fn name(&self) -> &str {
        self.declared_name
            .as_deref()
            .unwrap_or_else(|| self.folder())
    }
}

/// One assistant's projected MCP configuration.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct McpState {
    /// Availability of the configuration file.
    pub presence: Presence,
    /// Whether the supported server section was declared.
    pub has_server_section: bool,
    /// Declared servers keyed by name.
    #[serde(deserialize_with = "bounded::map::<_, _, _, 65536>")]
    pub servers: BTreeMap<String, Server>,
}

/// A location observed by the Skill collector.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LocationState {
    /// Stable source identity.
    pub source: SourceId,
    /// Directory availability.
    pub presence: Presence,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Projection {
    #[serde(deserialize_with = "bounded::vector::<_, _, { storage::MAX_SOURCES }>")]
    locations: Vec<LocationState>,
    #[serde(deserialize_with = "bounded::map::<_, _, _, 3>")]
    mcp: BTreeMap<Format, McpState>,
    lock: Presence,
    #[serde(deserialize_with = "bounded::vector::<_, _, 4096>")]
    skills: Vec<SkillState>,
    #[serde(deserialize_with = "bounded::vector::<_, _, 16384>")]
    findings: Vec<FindingKey>,
}

/// Projected environment and current coverage from a single bounded collection.
///
/// ```compile_fail,E0616
/// use zorki_core::environment::Observation;
///
/// fn clear_gaps(observation: &mut Observation) {
///     observation.gaps.clear();
/// }
/// ```
pub struct Observation {
    salt: Salt,
    projection: Projection,
    lines: BTreeMap<FindingKey, usize>,
    bodies_reviewed: usize,
    folder_labels: BTreeMap<SkillId, String>,
    manifest_capabilities: ManifestCapabilityCoverage,
    gaps: Vec<Gap>,
    reviewed_links: Vec<ReviewedLink>,
    packages: Option<PackageObservation>,
}

impl fmt::Debug for Observation {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Observation")
            .field("bodies_reviewed", &self.bodies_reviewed)
            .field("gaps", &self.gaps)
            .field("projection", &self.projection)
            .finish()
    }
}

impl Observation {
    fn project(
        inventory: Inventory,
        review: ReviewBuilder,
        reviewed_links: Vec<ReviewedLink>,
        packages: Option<PackageEvidence>,
        salt: Salt,
    ) -> Self {
        let (package_files, fingerprints) = match packages {
            Some(capture) => {
                let (files, fingerprints) = capture.into_inputs();
                (Some(files), Some(fingerprints))
            }
            None => (None, None),
        };
        let mut gaps = Vec::new();
        let mut folder_labels = BTreeMap::new();
        let mut skills = Vec::with_capacity(inventory.skill_count());
        let mut locations = Vec::new();
        for location in inventory.inputs().groups() {
            locations.push(LocationState {
                source: location.source.clone(),
                presence: match location.status {
                    Ok(()) => Presence::Present,
                    Err(InputIssue::Missing)
                        if location.source.scope == Scope::User
                            || !matches!(inventory.project(), ProjectScope::Unavailable(_)) =>
                    {
                        Presence::Absent
                    }
                    Err(_) => Presence::Unknown,
                },
            });
            for skill in &location.skills {
                let broken_metadata = skill.metadata().iter().any(|issue| {
                    matches!(
                        issue,
                        MetadataIssue::InvalidName | MetadataIssue::InvalidFrontmatter
                    )
                });
                let declared = !skill.metadata().iter().any(|issue| {
                    matches!(
                        issue,
                        MetadataIssue::Read(_)
                            | MetadataIssue::MissingFrontmatter
                            | MetadataIssue::InvalidFrontmatter
                            | MetadataIssue::MissingName
                            | MetadataIssue::InvalidName
                    )
                });
                if broken_metadata {
                    gaps.push(Gap::new(
                        Area::Manifest(skill.id().clone()),
                        InspectionKind::ManifestMetadata,
                        Reason::SkillMetadata,
                    ));
                }
                let body = review.persistent_fingerprint(skill);
                let state = SkillState {
                    id: skill.id().clone(),
                    declared_name: declared.then(|| skill.name().to_owned()),
                    origin: match skill.origin() {
                        Origin::LockFile(origin) => Some(origin.clone()),
                        _ => None,
                    },
                    origin_absent: skill.origin() == &Origin::NoLockEntry,
                    body,
                };
                if skill.folder() != state.folder() {
                    folder_labels.insert(skill.id().clone(), skill.folder().to_owned());
                }
                skills.push(state);
            }
        }
        let mut review = review.finish(&inventory, reviewed_links, package_files);
        let packages = review
            .packages
            .take()
            .zip(fingerprints)
            .map(|(review, fingerprints)| {
                let observation = PackageObservation {
                    review,
                    fingerprints,
                };
                observation.coverage_gaps(&mut gaps);
                observation
            });
        gaps.extend(review.gaps.into_iter().map(|gap| {
            Gap::new(
                match gap.target {
                    CoverageGapTarget::Project => Area::Project,
                    CoverageGapTarget::Source(source, path) => Area::Skills(source, path),
                    CoverageGapTarget::Manifest(skill) => Area::Manifest(skill),
                },
                gap.operation,
                Reason::Body(gap.reason),
            )
        }));
        let mut lines = BTreeMap::new();
        let mut findings = Vec::with_capacity(review.findings.len());
        for finding in review.findings {
            let id = finding.rule_id();
            let (target, line) = match finding.evidence {
                Evidence::Instruction { skill, line, .. } => {
                    (FindingTarget::Skill(skill), Some(line))
                }
                Evidence::Comparison(index) => {
                    let group = &review.comparisons[index];
                    let mut members: Vec<_> = group
                        .variants
                        .iter()
                        .flatten()
                        .chain(&group.unknown)
                        .cloned()
                        .collect();
                    members.sort_unstable();
                    (
                        FindingTarget::SameName {
                            name: group.name.clone(),
                            members,
                        },
                        None,
                    )
                }
            };
            let key = FindingKey {
                rule: id.as_str().into(),
                target,
            };
            if let Some(line) = line {
                lines.insert(key.clone(), line);
            }
            findings.push(key);
        }
        findings.sort_unstable();
        let lock = match inventory.lock() {
            LockStatus::NotChecked => Presence::NotChecked,
            LockStatus::Unavailable(InputIssue::Missing) => Presence::Absent,
            LockStatus::Read {
                skipped: 0,
                entries,
            } => {
                if review
                    .reviewed_links
                    .iter()
                    .any(|link| link.source.scope == Scope::Project)
                    && entries
                        .iter()
                        .any(|entry| entry.state == LockMatch::Unverified)
                {
                    gaps.push(Gap::new(
                        Area::Lock,
                        InspectionKind::Provenance,
                        Reason::LockAssociation,
                    ));
                }
                Presence::Present
            }
            other => {
                if !matches!(inventory.project(), ProjectScope::Unavailable(_)) {
                    gaps.push(Gap::with_outcome(
                        Area::Lock,
                        InspectionKind::LockFile,
                        other.inspection_outcome(),
                    ));
                }
                Presence::Unknown
            }
        };
        let mcp = inventory
            .into_assistants()
            .into_iter()
            .map(|candidate| {
                let outcome = candidate.inspection_record().outcome;
                let state = match candidate.result {
                    Ok(report) => {
                        let snapshot = report.into_after();
                        McpState {
                            presence: Presence::Present,
                            has_server_section: snapshot.has_server_section,
                            servers: snapshot.servers,
                        }
                    }
                    Err(issue) => {
                        let presence = if matches!(issue, ConfigurationIssue::Missing) {
                            Presence::Absent
                        } else {
                            gaps.push(Gap::with_outcome(
                                Area::Mcp(candidate.format),
                                InspectionKind::McpConfiguration,
                                outcome,
                            ));
                            Presence::Unknown
                        };
                        McpState {
                            presence,
                            has_server_section: false,
                            servers: BTreeMap::new(),
                        }
                    }
                };
                (candidate.format, state)
            })
            .collect();
        Self {
            salt,
            projection: Projection {
                locations,
                mcp,
                lock,
                skills,
                findings,
            },
            lines,
            bodies_reviewed: review.bodies_reviewed,
            folder_labels,
            manifest_capabilities: review.manifest_capabilities,
            gaps,
            reviewed_links: review.reviewed_links,
            packages,
        }
    }

    /// Number of successfully reviewed Skill bodies.
    pub fn bodies_reviewed(&self) -> usize {
        self.bodies_reviewed
    }

    /// Gaps that prevent accepting this collection as a complete baseline.
    pub fn gaps(&self) -> &[Gap] {
        &self.gaps
    }
}
