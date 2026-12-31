use crate::coverage::{
    InspectionKind as Kind, InspectionOutcome as Outcome, InspectionReason as Reason,
    InspectionRecord as Record, InspectionTarget as Target,
};

use super::{
    ArtifactIdRef, AssistantConfiguration, ConfigurationIssue, InputIssue, Inventory, LockStatus,
    MetadataIssue, Origin, ProjectScope, Skill, SkillLocation,
};

impl Inventory {
    /// Metadata, source, resource and lock observations in deterministic input order.
    pub fn inspection_records(&self) -> impl Iterator<Item = Record<'_>> {
        let project = match self.project {
            ProjectScope::Unavailable(issue) => Reason::Input(issue).incomplete(),
            ProjectScope::Selected | ProjectScope::WorkingDirectory => Outcome::Completed,
            _ => Outcome::OutOfScope(Reason::NotRequested),
        };
        let lock = self.lock.inspection_outcome();
        std::iter::once(Record::new(Target::Project, Kind::Project, project))
            .chain(std::iter::once(Record::new(
                Target::LockFile,
                Kind::LockFile,
                lock,
            )))
            .chain(
                self.assistants
                    .iter()
                    .map(AssistantConfiguration::inspection_record),
            )
            .chain(self.inputs().groups().iter().flat_map(move |location| {
                location_inspections(location).chain(
                    location
                        .skills
                        .iter()
                        .flat_map(move |skill| skill_inspections(skill, lock)),
                )
            }))
    }
}

impl AssistantConfiguration {
    pub(crate) fn inspection_record(&self) -> Record<'_> {
        let outcome = match &self.result {
            Ok(_) | Err(ConfigurationIssue::Missing) => Outcome::Completed,
            Err(ConfigurationIssue::Invalid(_)) => Reason::Configuration.incomplete(),
            Err(issue) => Reason::Input(issue.input_issue()).incomplete(),
        };
        Record::new(
            Target::McpConfiguration(self.format),
            Kind::McpConfiguration,
            outcome,
        )
    }
}

impl ConfigurationIssue {
    fn input_issue(&self) -> InputIssue {
        match self {
            Self::Missing => InputIssue::Missing,
            Self::LocationUnavailable => InputIssue::Unavailable,
            Self::UnsafePath => InputIssue::UnsafeEntry,
            Self::Read | Self::Invalid(_) => InputIssue::Unreadable,
            Self::TooLarge => InputIssue::FileLimit,
        }
    }
}

impl LockStatus {
    pub(crate) fn inspection_outcome(&self) -> Outcome {
        match self {
            Self::NotChecked => Outcome::OutOfScope(Reason::NotRequested),
            Self::Unavailable(InputIssue::Missing) | Self::Read { skipped: 0, .. } => {
                Outcome::Completed
            }
            Self::Unavailable(issue) => Reason::Input(*issue).incomplete(),
            Self::Read { .. } => Outcome::Partial(Reason::Lock),
            Self::Invalid | Self::UnsupportedVersion => Reason::Lock.incomplete(),
        }
    }
}

fn location_inspections(location: &SkillLocation) -> impl Iterator<Item = Record<'_>> {
    let source = &location.source;
    let outcome = match location.status {
        Ok(()) | Err(InputIssue::Missing) => Outcome::Completed,
        Err(issue) => Reason::Input(issue).incomplete(),
    };
    std::iter::once(Record::new(
        Target::source(source, None),
        Kind::SkillDiscovery,
        outcome,
    ))
    .chain(location.notices.iter().map(move |notice| {
        Record::new(
            Target::source(source, notice.relative_path.as_deref()),
            Kind::SkillEntry,
            Reason::Input(notice.issue).incomplete(),
        )
    }))
}

fn skill_inspections(skill: &Skill, lock: Outcome) -> impl Iterator<Item = Record<'_>> {
    let target = Target::Artifact(ArtifactIdRef::manifest(&skill.id));
    let metadata = skill.metadata.iter().find_map(|issue| match *issue {
        MetadataIssue::Read(issue) => Some(Reason::Input(issue)),
        MetadataIssue::InvalidFrontmatter => Some(Reason::SkillMetadata),
        _ => None,
    });
    let origin = match skill.origin {
        Origin::User => Outcome::OutOfScope(Reason::NotRequested),
        Origin::Unknown if !lock.is_incomplete() => Outcome::OutOfScope(Reason::NoLockFile),
        Origin::Unknown | Origin::Unverified => Reason::LockAssociation.incomplete(),
        Origin::Ambiguous | Origin::NoLockEntry | Origin::LockFile(_) => Outcome::Completed,
    };
    let resources = &skill.resources;
    let companion = [
        (Kind::ScriptCount, resources.scripts.map(|_| ())),
        (Kind::ReferencesDirectory, resources.references.map(|_| ())),
        (Kind::AssetsDirectory, resources.assets.map(|_| ())),
    ];
    [
        Record::new(
            target,
            Kind::ManifestMetadata,
            metadata.map_or(Outcome::Completed, Reason::incomplete),
        ),
        Record::new(target, Kind::Provenance, origin),
    ]
    .into_iter()
    .chain(companion.into_iter().map(move |(kind, result)| {
        let outcome = match result {
            Ok(()) => Outcome::Completed,
            Err(InputIssue::NotChecked) => Outcome::OutOfScope(Reason::NotRequested),
            Err(issue) => Reason::Input(issue).incomplete(),
        };
        Record::new(target, kind, outcome)
    }))
}
