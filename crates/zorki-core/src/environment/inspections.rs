use crate::base::{ArtifactId, ArtifactIdRef, Format, SkillId, SourceId};
use crate::coverage::{InspectionKind, InspectionOutcome, InspectionRecord, InspectionTarget};

use super::{Observation, Presence, Reason};

/// One area affected by incomplete collection.
#[derive(Clone, Debug)]
pub enum Area {
    /// The project root and its project-level locations.
    Project,
    /// A Skill directory and optionally a relative entry within it.
    Skills(SourceId, Option<String>),
    /// A known Skill manifest.
    Manifest(SkillId),
    /// An assistant's MCP configuration.
    Mcp(Format),
    /// The selected project's lock evidence.
    Lock,
    /// One Skill's scripts directory or an unnamed entry.
    Scripts(SkillId),
    /// A named direct entry in a Skill package.
    Script(ArtifactId),
}

/// Area and typed outcome for an incomplete observation.
#[derive(Clone, Debug)]
pub struct Gap {
    /// Source or object affected.
    pub area: Area,
    operation: InspectionKind,
    outcome: InspectionOutcome,
}

impl Gap {
    pub(super) fn new(area: Area, operation: InspectionKind, reason: Reason) -> Self {
        Self::with_outcome(area, operation, reason.incomplete())
    }

    pub(super) fn with_outcome(
        area: Area,
        operation: InspectionKind,
        outcome: InspectionOutcome,
    ) -> Self {
        debug_assert!(
            outcome.is_incomplete() || matches!(outcome, InspectionOutcome::OutOfScope(_))
        );
        Self {
            area,
            operation,
            outcome,
        }
    }

    /// Safe explanation for this comparison exception.
    pub fn reason(&self) -> Reason {
        self.outcome.reason().expect("coverage gap has a reason")
    }

    /// This exception as a typed inspection record.
    pub fn inspection_record(&self) -> InspectionRecord<'_> {
        let target = match &self.area {
            Area::Project => InspectionTarget::Project,
            Area::Skills(source, path) => InspectionTarget::source(source, path.as_deref()),
            Area::Manifest(skill) => InspectionTarget::Artifact(ArtifactIdRef::manifest(skill)),
            Area::Mcp(format) => InspectionTarget::McpConfiguration(*format),
            Area::Lock => InspectionTarget::LockFile,
            Area::Scripts(skill) if self.operation == InspectionKind::ScriptDirectory => {
                InspectionTarget::ScriptDirectory(skill)
            }
            Area::Scripts(skill) => InspectionTarget::UnidentifiedScript(skill),
            Area::Script(artifact) => InspectionTarget::Artifact(artifact.as_borrowed()),
        };
        InspectionRecord::new(target, self.operation, self.outcome)
    }
}

impl Observation {
    /// Current source, manifest, script and configuration checks and scoped exceptions.
    pub fn inspection_records(&self) -> impl Iterator<Item = InspectionRecord<'_>> {
        let sources = self.projection.locations.iter().filter_map(|location| {
            completed(
                InspectionTarget::source(&location.source, None),
                InspectionKind::SkillDiscovery,
                location.presence,
            )
        });
        let configurations = self.projection.mcp.iter().filter_map(|(&format, state)| {
            completed(
                InspectionTarget::McpConfiguration(format),
                InspectionKind::McpConfiguration,
                state.presence,
            )
        });
        let lock = completed(
            InspectionTarget::LockFile,
            InspectionKind::LockFile,
            self.projection.lock,
        );
        let bodies = self
            .projection
            .skills
            .iter()
            .filter(|skill| skill.body.is_some())
            .map(|skill| {
                InspectionRecord::new(
                    InspectionTarget::Artifact(ArtifactIdRef::manifest(&skill.id)),
                    InspectionKind::ManifestBody,
                    InspectionOutcome::Completed,
                )
            })
            .chain(
                self.gaps
                    .iter()
                    .filter(|gap| gap.operation == InspectionKind::ManifestBody)
                    .map(Gap::inspection_record),
            );
        sources
            .chain(configurations)
            .chain(lock)
            .chain(bodies.flat_map(|body| self.manifest_capabilities.records(body)))
            .chain(
                self.packages
                    .iter()
                    .flat_map(|package| package.review.inspection_records()),
            )
            .chain(
                self.gaps
                    .iter()
                    .filter(|gap| {
                        !matches!(gap.area, Area::Scripts(_) | Area::Script(_))
                            && !matches!(
                                gap.operation,
                                InspectionKind::ManifestBody | InspectionKind::ManifestCapabilities
                            )
                    })
                    .map(Gap::inspection_record),
            )
    }
}

fn completed(
    target: InspectionTarget<'_>,
    kind: InspectionKind,
    presence: Presence,
) -> Option<InspectionRecord<'_>> {
    let outcome = match presence {
        Presence::Present | Presence::Absent => InspectionOutcome::Completed,
        Presence::NotChecked => InspectionOutcome::OutOfScope(Reason::NotRequested),
        Presence::Unknown => return None,
    };
    Some(InspectionRecord::new(target, kind, outcome))
}
