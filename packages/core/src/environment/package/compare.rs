use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use crate::analysis::{MANIFEST_CAPABILITY_VERSION, SCRIPT_EVIDENCE_VERSION};
use crate::base::{ArtifactIdRef, Language};
use crate::coverage::{CodeCoverage, InspectionKind, InspectionOutcome};
use crate::environment::compare::SourceComparison;
use crate::environment::{Area, Change, Gap, Reason, SkillChange, SkillField, SkillState};
use crate::evidence::{Capability, CodeEvidence, CodeMatch, TextEvidence};
use crate::skill_package::{CapabilitySources, PackageReport, ScriptOutcome};

use super::PackageObservation;
use super::storage::{PackageProjection, StoredPackage, StoredScript};

/// Independent sources of capability evidence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CapabilitySource {
    /// Observed in a script.
    Code,
    /// A matching direct instruction.
    Instruction,
    /// A matching Markdown shell example.
    Example,
}

/// A change in one capability and evidence source.
#[derive(Debug)]
pub struct CapabilityChange {
    /// Category compared.
    pub capability: Capability,
    /// Evidence source compared.
    pub source: CapabilitySource,
    /// Added, removed, or unknown under incomplete coverage or ambiguous evidence.
    pub change: Change,
}

/// A direct script outcome or a changed capability binding.
#[derive(Debug)]
pub struct ScriptChange<'a> {
    /// Package-qualified logical identity.
    pub artifact: ArtifactIdRef<'a>,
    /// Byte comparison. None means the original bytes match.
    pub content: Option<Change>,
    /// Changes in this file's code capabilities.
    pub capabilities: Vec<CapabilityChange>,
    /// Current observations and their current physical lines.
    pub evidence: &'a [CodeEvidence],
    /// Current candidates whose tracked name may have been reassigned.
    pub ambiguous: &'a [CodeEvidence],
}

/// Evidence for one capability on one side of a comparison.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Presence {
    Absent,
    Ambiguous,
    Observed,
}

impl Presence {
    fn new(observed: bool, ambiguous: bool) -> Self {
        if observed {
            Self::Observed
        } else if ambiguous {
            Self::Ambiguous
        } else {
            Self::Absent
        }
    }
}

/// One changed or incompletely assessed Skill, including package evidence.
#[derive(Debug)]
pub struct PackageChange<'a> {
    /// Outcome of the combined Skill comparison.
    pub change: Change,
    /// Baseline Skill, if observed then.
    pub before: Option<&'a SkillState>,
    /// Current Skill, with origin withheld when the association cannot be compared.
    pub after: Option<Cow<'a, SkillState>>,
    /// Changes to name, body and local origin.
    pub fields: Vec<SkillField>,
    /// Normalized manifest-body comparison. None means the bodies match.
    pub body: Option<Change>,
    /// File-level changes in path order.
    pub scripts: Vec<ScriptChange<'a>>,
    /// Skill-level changes in category and source order.
    pub capabilities: Vec<CapabilityChange>,
    /// Current text and code observations for this Skill.
    pub current: Option<&'a PackageReport>,
}

impl PackageChange<'_> {
    /// The Skill identity and current display name if available.
    pub fn skill(&self) -> Option<&SkillState> {
        self.after.as_deref().or(self.before)
    }
}

/// Package changes and version compatibility for each evidence source.
#[derive(Debug)]
pub struct PackageChanges<'a> {
    /// Skill changes ordered by source and relative manifest path.
    skills: Vec<PackageChange<'a>>,
    /// Whether the baseline and current packages contain possible unread code.
    unread_code: (bool, bool),
    /// Whether script capability evidence is comparable.
    code_comparable: bool,
    /// Whether manifest capability evidence is comparable.
    manifest_comparable: bool,
    /// Baseline and current script analyzer versions.
    script_versions: (&'a str, &'static str),
    /// Baseline and current manifest capability analyzer versions.
    manifest_versions: (&'a str, &'static str),
}

impl<'a> PackageChanges<'a> {
    /// Skill changes ordered by source and relative manifest path.
    pub fn skills(&self) -> &[PackageChange<'a>] {
        &self.skills
    }

    /// Whether either side contains possible code outside the comparison.
    pub const fn limited(&self) -> bool {
        self.unread_code.0 || self.unread_code.1
    }

    /// Whether the baseline and current packages contain possible unread code.
    pub const fn unread_code(&self) -> (bool, bool) {
        self.unread_code
    }

    /// Whether script capability evidence is comparable.
    pub const fn code_comparable(&self) -> bool {
        self.code_comparable
    }

    /// Whether manifest capability evidence is comparable.
    pub const fn manifest_comparable(&self) -> bool {
        self.manifest_comparable
    }

    /// Baseline and current script analyzer versions.
    pub const fn script_versions(&self) -> (&'a str, &'static str) {
        self.script_versions
    }

    /// Baseline and current manifest capability analyzer versions.
    pub const fn manifest_versions(&self) -> (&'a str, &'static str) {
        self.manifest_versions
    }
}

impl PackageProjection {
    pub(in crate::environment) fn compare<'a>(
        &'a self,
        current: &'a PackageObservation,
        sides: (&'a [SkillState], &'a [SkillState]),
        environment: &[SkillChange<'a>],
        sources: &SourceComparison<'_>,
        gaps: &mut Cow<'a, [Gap]>,
    ) -> PackageChanges<'a> {
        let env_by_skill: BTreeMap<_, _> = environment
            .iter()
            .filter_map(|change| Some((&change.skill()?.id, change)))
            .collect();
        let prior: BTreeMap<_, _> = self
            .skills
            .iter()
            .map(|package| (&package.skill, package))
            .collect();
        let observed: BTreeMap<_, _> = current
            .review
            .packages()
            .iter()
            .map(|package| (package.skill(), package))
            .collect();
        let ids: BTreeSet<_> = prior.keys().chain(observed.keys()).copied().collect();
        let mut report = PackageChanges {
            skills: Vec::new(),
            unread_code: (
                self.skills.iter().any(|package| package.unread_code),
                current.review.summary().is_limited(),
            ),
            code_comparable: self.script_analyzer == SCRIPT_EVIDENCE_VERSION,
            manifest_comparable: self.manifest_analyzer == MANIFEST_CAPABILITY_VERSION,
            script_versions: (&self.script_analyzer, SCRIPT_EVIDENCE_VERSION),
            manifest_versions: (&self.manifest_analyzer, MANIFEST_CAPABILITY_VERSION),
        };
        for id in ids {
            let before = super::super::compare::find_skill(sides.0, id);
            let after = super::super::compare::find_skill(sides.1, id);
            let env = env_by_skill.get(id).copied();
            let addition = sources.addition(&id.source);
            let manifest_removed = env.is_some_and(|change| change.change == Change::Removed);
            let old = prior.get(id).copied();
            let new = observed.get(id).copied();
            let directory = new.map_or(
                InspectionOutcome::Skipped(Reason::ManifestUnavailable),
                |package| package.directory_inspection().outcome,
            );
            if new.is_none()
                && (manifest_removed || after.is_some())
                && old.is_some_and(|package| !package.scripts.is_empty())
            {
                gaps.to_mut().push(Gap::with_outcome(
                    Area::Scripts(id.clone()),
                    InspectionKind::ScriptDirectory,
                    directory,
                ));
            }
            let files = FileComparison {
                observation: current,
                old,
                new,
                directory,
                comparable: report.code_comparable,
                addition,
            };
            let (scripts, scope_changed) = files.compare(gaps);
            let capabilities =
                compare_capabilities(old, new, manifest_removed, scope_changed, &report, addition);
            let body = body_change(before, after, manifest_removed, addition);
            let changed = scripts.iter().any(|file| {
                file.content.is_some_and(|kind| kind != Change::Unknown)
                    || file
                        .capabilities
                        .iter()
                        .any(|cap| cap.change != Change::Unknown)
            }) || capabilities.iter().any(|cap| cap.change != Change::Unknown);
            let change = match env.map(|change| change.change) {
                Some(kind @ (Change::Added | Change::Modified | Change::Removed)) => kind,
                Some(Change::Unknown) if addition == Change::Unknown => Change::Unknown,
                _ if changed => Change::Modified,
                Some(Change::Unknown) => Change::Unknown,
                _ if !scripts.is_empty() || !capabilities.is_empty() => Change::Unknown,
                _ => continue,
            };
            report.skills.push(PackageChange {
                change,
                before,
                after: after
                    .map(|skill| skill.for_comparison(sources.origin_covered(before, skill))),
                body,
                scripts,
                capabilities,
                current: new,
                fields: env.map_or_else(Vec::new, |change| change.fields.clone()),
            });
        }
        report
    }
}

fn body_change(
    before: Option<&SkillState>,
    after: Option<&SkillState>,
    manifest_removed: bool,
    addition: Change,
) -> Option<Change> {
    match (before, after) {
        (_, Some(now)) if now.body.is_none() => Some(Change::Unknown),
        (Some(old), Some(now)) => (old.body != now.body).then_some(Change::Modified),
        (Some(_), None) => Some(if manifest_removed {
            Change::Removed
        } else {
            Change::Unknown
        }),
        (None, Some(_)) => Some(addition),
        (None, None) => None,
    }
}

struct FileComparison<'a> {
    observation: &'a PackageObservation,
    old: Option<&'a StoredPackage>,
    new: Option<&'a PackageReport>,
    directory: InspectionOutcome,
    comparable: bool,
    addition: Change,
}

impl<'a> FileComparison<'a> {
    fn compare(&self, gaps: &mut Cow<'a, [Gap]>) -> (Vec<ScriptChange<'a>>, bool) {
        let old_files: BTreeMap<_, _> = self
            .old
            .into_iter()
            .flat_map(|package| &package.scripts)
            .map(|file| (&*file.path, file))
            .collect();
        let new_entries: BTreeMap<_, _> = self
            .new
            .into_iter()
            .flat_map(PackageReport::script_entries)
            .filter_map(|entry| Some((entry.script().relative_path()?, entry)))
            .collect();
        let skill = self
            .new
            .map(PackageReport::skill)
            .or(self.old.map(|package| &package.skill));
        let Some(skill) = skill else {
            return (Vec::new(), false);
        };
        let paths: BTreeSet<_> = old_files
            .keys()
            .chain(new_entries.keys())
            .copied()
            .collect();
        let mut scope_changed = false;
        let mut changes = Vec::new();
        for path in paths {
            let Some(artifact) = ArtifactIdRef::script(skill, path) else {
                continue;
            };
            let old = old_files.get(path).copied();
            let new = new_entries.get(path).map(|entry| &entry.script().outcome);
            let now_outside = matches!(
                new,
                Some(
                    ScriptOutcome::Unsupported
                        | ScriptOutcome::UnanalyzedCode
                        | ScriptOutcome::Nested
                )
            );
            let outside = old.is_some() && (now_outside || !supported(artifact));
            if outside {
                scope_changed = true;
                let language = artifact
                    .relative_path()
                    .strip_prefix("scripts/")
                    .and_then(Language::from_filename);
                gaps.to_mut().push(Gap::with_outcome(
                    Area::Script(artifact.into_owned()),
                    InspectionKind::ScriptAnalysis(language),
                    InspectionOutcome::OutOfScope(Reason::ScriptScope),
                ));
            }
            if old.is_none() && (now_outside || !supported(artifact)) {
                continue;
            }
            let digest = (!outside && new.is_some())
                .then(|| self.observation.fingerprint(artifact))
                .flatten();
            let covered_absence = !outside && new.is_none() && self.directory.is_completed();
            let content = match (old, digest) {
                (Some(old), Some(digest)) => {
                    (old.fingerprint != digest).then_some(Change::Modified)
                }
                (None, Some(_)) => Some(self.addition),
                (Some(_), None) if covered_absence => Some(Change::Removed),
                (Some(_), None) => Some(Change::Unknown),
                (None, None) if new.is_some() => Some(Change::Unknown),
                (None, None) => continue,
            };
            let (evidence, ambiguous, complete) = match new {
                Some(outcome @ ScriptOutcome::Inspected(review)) if digest.is_some() => (
                    &*review.evidence,
                    &*review.ambiguous,
                    outcome.inspection_outcome().is_completed(),
                ),
                _ => (&[][..], &[][..], covered_absence),
            };
            let capabilities = if self.comparable {
                Capability::ALL
                    .into_iter()
                    .filter_map(|capability| {
                        let previously = Presence::new(
                            old.is_some_and(|file| has_id(&file.code, capability)),
                            old.is_some_and(|file| has_id(&file.ambiguous, capability)),
                        );
                        let currently = Presence::new(
                            evidence.iter().any(|item| item.capability == capability),
                            ambiguous.iter().any(|item| item.capability == capability),
                        );
                        capability_change(
                            capability,
                            CapabilitySource::Code,
                            previously,
                            currently,
                            complete,
                            self.addition,
                        )
                    })
                    .collect()
            } else {
                Vec::new()
            };
            if content.is_some() || !capabilities.is_empty() {
                changes.push(ScriptChange {
                    artifact,
                    content,
                    capabilities,
                    evidence,
                    ambiguous,
                });
            }
        }
        (changes, scope_changed)
    }
}

fn supported(artifact: ArtifactIdRef<'_>) -> bool {
    artifact
        .relative_path()
        .strip_prefix("scripts/")
        .and_then(Language::from_filename)
        .is_some()
}

fn compare_capabilities(
    old: Option<&StoredPackage>,
    new: Option<&PackageReport>,
    manifest_removed: bool,
    scope_changed: bool,
    versions: &PackageChanges<'_>,
    addition: Change,
) -> Vec<CapabilityChange> {
    let mut changes = Vec::new();
    let code_covered = !scope_changed
        && new.is_some_and(|package| {
            // Unread code can still contain an operation that left the supported scripts.
            matches!(
                package.code_coverage(),
                CodeCoverage::Complete | CodeCoverage::NoSupportedScripts
            )
        });
    // Unread baseline code could already contain an operation that is first observed now.
    let code_addition = if old.is_some_and(|package| package.unread_code) {
        Change::Unknown
    } else {
        addition
    };
    for capability in Capability::ALL {
        let current = new.map(|package| package.sources(capability));
        if versions.code_comparable {
            let stored = |ids: fn(&StoredScript) -> &[Box<str>]| {
                old.is_some_and(|package| {
                    package
                        .scripts
                        .iter()
                        .any(|file| has_id(ids(file), capability))
                })
            };
            let before = Presence::new(stored(|file| &file.code), stored(|file| &file.ambiguous));
            let after = match current.as_ref().map(CapabilitySources::code_match) {
                Some(CodeMatch::Observed) => Presence::Observed,
                Some(CodeMatch::Ambiguous) => Presence::Ambiguous,
                _ => Presence::Absent,
            };
            changes.extend(capability_change(
                capability,
                CapabilitySource::Code,
                before,
                after,
                code_covered,
                code_addition,
            ));
        }
        if versions.manifest_comparable {
            let text = current.as_ref().map(|sources| sources.text);
            let covered = manifest_removed
                || text.is_some_and(|text| !matches!(text, TextEvidence::Unknown(_)));
            let direct = matches!(
                text,
                Some(TextEvidence::Direct(_) | TextEvidence::DirectAndExample { .. })
            );
            let example = matches!(
                text,
                Some(TextEvidence::ExampleOnly(_) | TextEvidence::DirectAndExample { .. })
            );
            let before_direct = old.is_some_and(|package| has_id(&package.direct, capability));
            let before_example = old.is_some_and(|package| has_id(&package.examples, capability));
            changes.extend(capability_change(
                capability,
                CapabilitySource::Instruction,
                Presence::new(before_direct, false),
                Presence::new(direct, false),
                covered,
                addition,
            ));
            changes.extend(capability_change(
                capability,
                CapabilitySource::Example,
                Presence::new(before_example, false),
                Presence::new(example, false),
                covered,
                addition,
            ));
        }
    }
    changes
}

fn has_id(ids: &[Box<str>], capability: Capability) -> bool {
    ids.binary_search_by(|id| id.as_ref().cmp(capability.id()))
        .is_ok()
}

fn capability_change(
    capability: Capability,
    source: CapabilitySource,
    before: Presence,
    after: Presence,
    covered: bool,
    addition: Change,
) -> Option<CapabilityChange> {
    let change = match (before, after) {
        (Presence::Absent, Presence::Observed) => addition,
        (Presence::Observed, Presence::Absent) if covered => Change::Removed,
        (Presence::Observed, Presence::Absent)
        | (Presence::Ambiguous, Presence::Observed)
        | (Presence::Observed | Presence::Absent, Presence::Ambiguous) => Change::Unknown,
        // Unchanged evidence, or a candidate that disappeared without being confirmed.
        _ => return None,
    };
    Some(CapabilityChange {
        capability,
        source,
        change,
    })
}
