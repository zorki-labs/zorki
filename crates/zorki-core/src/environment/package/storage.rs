use serde::{Deserialize, Serialize};

use crate::analysis::{MANIFEST_CAPABILITY_VERSION, SCRIPT_EVIDENCE_VERSION};
use crate::base::{ArtifactIdRef, Fingerprint, Language, SkillId, bounded};
use crate::coverage::CodeCoverage;
use crate::environment::{BaselineError, SkillState};
use crate::evidence::{Capability, CodeEvidence, TextEvidence};
use crate::skill_package::{PackageFiles, ScriptOutcome};

use super::PackageObservation;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::environment) struct PackageProjection {
    pub(super) manifest_analyzer: String,
    pub(super) script_analyzer: String,
    #[serde(deserialize_with = "bounded::vector::<_, _, 4096>")]
    pub(super) skills: Vec<StoredPackage>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Directory {
    Absent,
    Listed,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StoredPackage {
    pub(super) skill: SkillId,
    directory: Directory,
    /// Possible code was left unread, so an unlisted capability was unknown.
    pub(super) unread_code: bool,
    #[serde(deserialize_with = "bounded::vector::<_, _, 32>")]
    pub(super) direct: Vec<Box<str>>,
    #[serde(deserialize_with = "bounded::vector::<_, _, 32>")]
    pub(super) examples: Vec<Box<str>>,
    #[serde(deserialize_with = "bounded::vector::<_, _, 4096>")]
    pub(super) scripts: Vec<StoredScript>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StoredScript {
    pub(super) path: Box<str>,
    pub(super) fingerprint: Fingerprint,
    #[serde(deserialize_with = "bounded::vector::<_, _, 32>")]
    pub(super) code: Vec<Box<str>>,
    /// Candidates that neither confirm nor rule out a capability.
    #[serde(deserialize_with = "bounded::vector::<_, _, 32>")]
    pub(super) ambiguous: Vec<Box<str>>,
}

impl PackageProjection {
    pub(in crate::environment) fn capture(
        observation: PackageObservation,
    ) -> Result<Self, BaselineError> {
        let report = &observation.review;
        let mut skills = Vec::with_capacity(report.packages().len());
        for package in report.packages() {
            let directory = match package.files() {
                PackageFiles::Absent => Directory::Absent,
                PackageFiles::Listed(_) => Directory::Listed,
                _ => return Err(BaselineError::Partial),
            };
            let mut direct = Vec::new();
            let mut examples = Vec::new();
            for source in package.matched_capabilities() {
                match source.text {
                    TextEvidence::Direct(_) => direct.push(source.capability.id().into()),
                    TextEvidence::ExampleOnly(_) => examples.push(source.capability.id().into()),
                    TextEvidence::DirectAndExample { .. } => {
                        direct.push(source.capability.id().into());
                        examples.push(source.capability.id().into());
                    }
                    TextEvidence::Unknown(_) => return Err(BaselineError::Partial),
                    TextEvidence::Absent => {}
                }
            }
            let mut scripts = Vec::new();
            for entry in package.script_entries() {
                if let ScriptOutcome::Inspected(report) = &entry.script().outcome {
                    let artifact = entry.artifact().ok_or(BaselineError::Invalid)?;
                    let fingerprint = observation
                        .fingerprint(artifact)
                        .ok_or(BaselineError::Partial)?;
                    scripts.push(StoredScript {
                        path: artifact.relative_path().into(),
                        fingerprint,
                        code: capability_ids(&report.evidence),
                        ambiguous: capability_ids(&report.ambiguous),
                    });
                }
            }
            direct.sort_unstable();
            examples.sort_unstable();
            scripts.sort_unstable_by(|left, right| left.path.cmp(&right.path));
            skills.push(StoredPackage {
                skill: package.skill().clone(),
                directory,
                unread_code: package.code_coverage() == CodeCoverage::Limited,
                direct,
                examples,
                scripts,
            });
        }
        skills.sort_unstable_by(|left, right| left.skill.cmp(&right.skill));
        Ok(Self {
            manifest_analyzer: MANIFEST_CAPABILITY_VERSION.into(),
            script_analyzer: SCRIPT_EVIDENCE_VERSION.into(),
            skills,
        })
    }

    pub(in crate::environment) fn validate(
        &self,
        skills: &[SkillState],
    ) -> Result<usize, BaselineError> {
        if self.skills.len() != skills.len()
            || !valid_version(&self.manifest_analyzer, "manifest-cap-v")
            || !valid_version(&self.script_analyzer, "packages-v")
        {
            return Err(BaselineError::Invalid);
        }
        let mut files = 0;
        let mut records = 0;
        for (package, skill) in self.skills.iter().zip(skills) {
            if package.skill != skill.id
                || !valid_ids(
                    &package.direct,
                    self.manifest_analyzer == MANIFEST_CAPABILITY_VERSION,
                )
                || !valid_ids(
                    &package.examples,
                    self.manifest_analyzer == MANIFEST_CAPABILITY_VERSION,
                )
                || !package
                    .scripts
                    .is_sorted_by(|left, right| left.path < right.path)
                || (matches!(package.directory, Directory::Absent)
                    && (package.unread_code || !package.scripts.is_empty()))
            {
                return Err(BaselineError::Invalid);
            }
            files += package.scripts.len();
            if files > 4096 {
                return Err(BaselineError::Limit);
            }
            records += 1 + package.direct.len() + package.examples.len();
            for script in &package.scripts {
                let path = &*script.path;
                let same_analyzer = self.script_analyzer == SCRIPT_EVIDENCE_VERSION;
                if path.len() > 4096
                    || ArtifactIdRef::script(&package.skill, path).is_none()
                    || (same_analyzer
                        && path
                            .strip_prefix("scripts/")
                            .and_then(Language::from_filename)
                            .is_none())
                    || !valid_ids(&script.code, same_analyzer)
                    || !valid_ids(&script.ambiguous, same_analyzer)
                    || script
                        .ambiguous
                        .iter()
                        .any(|id| script.code.binary_search(id).is_ok())
                {
                    return Err(BaselineError::Invalid);
                }
                records += 1 + script.code.len() + script.ambiguous.len();
            }
        }
        Ok(records)
    }
}

fn capability_ids(evidence: &[CodeEvidence]) -> Vec<Box<str>> {
    let mut ids: Vec<Box<str>> = evidence
        .iter()
        .map(|item| item.capability.id().into())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn valid_version(version: &str, prefix: &str) -> bool {
    version.strip_prefix(prefix).is_some_and(|number| {
        (1..=16).contains(&number.len()) && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

fn valid_ids(ids: &[Box<str>], current: bool) -> bool {
    ids.len() <= 32
        && ids.is_sorted_by(|left, right| left < right)
        && ids.iter().all(|id| {
            if current {
                Capability::ALL
                    .iter()
                    .any(|capability| capability.id() == &**id)
            } else {
                id.strip_prefix("CAP-").is_some_and(|number| {
                    (3..=8).contains(&number.len())
                        && number.bytes().all(|byte| byte.is_ascii_digit())
                })
            }
        })
}
