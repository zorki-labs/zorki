mod compare;
mod storage;

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::base::{ArtifactIdRef, ArtifactKind, Fingerprint, InputIssue, Language, Salt, SkillId};
use crate::coverage::{InspectionTarget, Problem};
use crate::skill_package::{PackageFiles, PackageReview, Script, ScriptOutcome, inspect};

use super::{Area, Gap};

pub use compare::{
    CapabilityChange, CapabilitySource, PackageChange, PackageChanges, ScriptChange,
};
pub(super) use storage::PackageProjection;

type Fingerprints = BTreeMap<SkillId, BTreeMap<Box<str>, Fingerprint>>;

/// One script observation with any fingerprint produced by the same read.
pub struct CapturedScript {
    script: Script,
    fingerprint: Option<ScriptFingerprint>,
}

struct ScriptFingerprint {
    skill: SkillId,
    session: Arc<()>,
    digest: Fingerprint,
}

impl CapturedScript {
    /// Record a directory entry without a bounded script read.
    ///
    /// Analyzer output supplied here is treated as unchecked.
    pub fn unverified(mut script: Script) -> Self {
        if matches!(script.outcome, ScriptOutcome::Inspected(_)) {
            script.outcome = ScriptOutcome::Skipped(Problem::Input(InputIssue::NotChecked));
        }
        Self {
            script,
            fingerprint: None,
        }
    }

    fn into_input(self, skill: &SkillId, session: &Arc<()>) -> (Script, Option<Fingerprint>) {
        let Self {
            mut script,
            fingerprint,
        } = self;
        let fingerprint = fingerprint.and_then(|captured| {
            if &captured.skill == skill && Arc::ptr_eq(&captured.session, session) {
                Some(captured.digest)
            } else {
                script.outcome = ScriptOutcome::Skipped(Problem::Input(InputIssue::NotChecked));
                None
            }
        });
        (script, fingerprint)
    }
}

#[derive(Default)]
pub(super) struct PackageEvidence {
    session: Arc<()>,
    files: BTreeMap<SkillId, PackageFiles<CapturedScript>>,
}

/// Borrow the package collector of a baseline session.
pub struct PackageCapture<'a> {
    evidence: &'a mut PackageEvidence,
    salt: Salt,
}

impl PackageEvidence {
    pub(super) fn capture(&mut self, salt: Salt) -> PackageCapture<'_> {
        PackageCapture {
            evidence: self,
            salt,
        }
    }
}

impl PackageCapture<'_> {
    /// Build one observation from the original bytes of a consistently read script.
    ///
    /// Each attempt has its own outcome and fingerprint. Submit the chosen
    /// observation to [`Self::record`].
    pub fn inspect_script(
        &self,
        artifact: ArtifactIdRef<'_>,
        language: Language,
        bytes: &[u8],
    ) -> CapturedScript {
        if artifact.kind() != ArtifactKind::SkillScript {
            return CapturedScript::unverified(Script::unavailable_name());
        }
        let path = artifact.relative_path().to_owned();
        let outcome = match inspect(language, bytes) {
            Ok(report) => ScriptOutcome::Inspected(report),
            Err(problem) => ScriptOutcome::Skipped(problem),
        };
        let fingerprint =
            (!matches!(outcome, ScriptOutcome::Skipped(Problem::Input(_)))).then(|| {
                ScriptFingerprint {
                    skill: artifact.skill().clone(),
                    session: Arc::clone(&self.evidence.session),
                    digest: self.salt.script_fingerprint(bytes),
                }
            });
        CapturedScript {
            script: Script { path, outcome },
            fingerprint,
        }
    }

    /// Record the directory outcome and its observed entries.
    ///
    /// Repeating a Skill identity discards its package evidence and marks coverage ambiguous.
    /// Reads from another Skill or session, and repeated names, leave coverage incomplete.
    pub fn record(&mut self, skill: SkillId, files: PackageFiles<CapturedScript>) {
        self.evidence
            .files
            .entry(skill)
            .and_modify(|previous| *previous = PackageFiles::Skipped(InputIssue::AmbiguousIdentity))
            .or_insert(files);
    }
}

impl PackageEvidence {
    pub(super) fn into_inputs(self) -> (BTreeMap<SkillId, PackageFiles>, Fingerprints) {
        let mut fingerprints = BTreeMap::new();
        let files = self
            .files
            .into_iter()
            .map(|(skill, files)| {
                let files = match files {
                    PackageFiles::ManifestUnavailable => PackageFiles::ManifestUnavailable,
                    PackageFiles::Skipped(issue) => PackageFiles::Skipped(issue),
                    PackageFiles::Absent => PackageFiles::Absent,
                    PackageFiles::Listed(mut scripts) => {
                        scripts.sort_unstable_by(|left, right| {
                            left.script
                                .relative_path()
                                .cmp(&right.script.relative_path())
                        });
                        scripts.dedup_by(|next, first| {
                            let repeated = next
                                .script
                                .relative_path()
                                .is_some_and(|path| first.script.relative_path() == Some(path));
                            if repeated {
                                first.fingerprint = None;
                                first.script.outcome =
                                    ScriptOutcome::Skipped(Problem::Input(InputIssue::NotChecked));
                            }
                            repeated
                        });
                        let mut hashes = BTreeMap::new();
                        let scripts = scripts
                            .into_iter()
                            .map(|entry| {
                                let (script, fingerprint) = entry.into_input(&skill, &self.session);
                                if let Some(fingerprint) = fingerprint {
                                    hashes.insert(script.path.as_str().into(), fingerprint);
                                }
                                script
                            })
                            .collect();
                        if !hashes.is_empty() {
                            fingerprints.insert(skill.clone(), hashes);
                        }
                        PackageFiles::Listed(scripts)
                    }
                };
                (skill, files)
            })
            .collect();
        (files, fingerprints)
    }
}

pub(super) struct PackageObservation {
    pub(super) review: PackageReview,
    pub(super) fingerprints: Fingerprints,
}

impl PackageObservation {
    pub(super) fn coverage_gaps(&self, gaps: &mut Vec<Gap>) {
        for record in self.review.inspection_records() {
            if !record.outcome.is_incomplete() {
                continue;
            }
            let area = match record.target {
                InspectionTarget::ScriptDirectory(skill)
                | InspectionTarget::UnidentifiedScript(skill) => Area::Scripts(skill.clone()),
                InspectionTarget::Artifact(artifact) => Area::Script(artifact.into_owned()),
                _ => continue,
            };
            gaps.push(Gap::with_outcome(area, record.operation, record.outcome));
        }
    }

    fn fingerprint(&self, artifact: ArtifactIdRef<'_>) -> Option<Fingerprint> {
        self.fingerprints
            .get(artifact.skill())?
            .get(artifact.relative_path())
            .copied()
    }
}

#[cfg(test)]
mod tests {
    use crate::base::{MAX_INPUT_BYTES, SourceId};

    use super::*;

    #[test]
    fn a_rejected_read_cannot_reuse_the_digest_of_a_successful_read() {
        let skill = SkillId {
            source: SourceId::SELECTED_PACKAGE,
            relative_path: "SKILL.md".parse().unwrap(),
        };
        let a = ArtifactIdRef::script(&skill, "scripts/a.py").unwrap();
        let mut evidence = PackageEvidence::default();
        let capture = evidence.capture(Salt::new([173; 32]));
        let accepted = capture.inspect_script(a, Language::Python, b"print('summary')\n");
        let rejected =
            capture.inspect_script(a, Language::Python, &vec![b' '; MAX_INPUT_BYTES + 1]);

        assert_eq!(
            rejected.script.outcome,
            ScriptOutcome::Skipped(Problem::Input(InputIssue::FileLimit))
        );
        assert!(rejected.fingerprint.is_none());
        assert!(accepted.fingerprint.is_some());
    }

    #[test]
    fn a_read_for_a_different_skill_or_session_is_unchecked() {
        let skill = SkillId {
            source: SourceId::SELECTED_PACKAGE,
            relative_path: "SKILL.md".parse().unwrap(),
        };
        let other_skill = SkillId {
            relative_path: "other/SKILL.md".parse().unwrap(),
            ..skill.clone()
        };
        let artifact = ArtifactIdRef::script(&skill, "scripts/a.py").unwrap();
        let mut evidence = PackageEvidence::default();
        let other_session = PackageEvidence::default();
        let bytes = b"print('summary')\n";
        let capture = evidence.capture(Salt::new([173; 32]));
        let wrong_skill = capture.inspect_script(artifact, Language::Python, bytes);
        let wrong_session = capture.inspect_script(artifact, Language::Python, bytes);
        for (read, requested, session) in [
            (wrong_skill, &other_skill, &evidence.session),
            (wrong_session, &skill, &other_session.session),
        ] {
            let (script, fingerprint) = read.into_input(requested, session);
            assert_eq!(
                script.outcome,
                ScriptOutcome::Skipped(Problem::Input(InputIssue::NotChecked))
            );
            assert!(fingerprint.is_none());
        }
    }
}
