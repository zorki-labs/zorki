mod sources;

use std::borrow::Cow;
use std::collections::BTreeSet;

use super::{
    Area, Baseline, BaselineError, FindingKey, FindingTarget, Gap, LocationState, McpState,
    Observation, PackageChanges, Presence, Reason, SkillState,
};
use crate::base::{Format, Scope, SkillId, SourceId};
use crate::coverage::{InspectionKind, InspectionRecord, SkipReason};
use crate::model::{ChangeKind, Server};
use crate::rules::RULESET;

pub(super) use sources::SourceComparison;

/// Outcome for one observed Skill or MCP server.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Change {
    /// Newly observed.
    Added,
    /// Supported evidence changed.
    Modified,
    /// Confirmed absent.
    Removed,
    /// Evidence on either side could not establish the outcome.
    Unknown,
}

/// Independent fields of a modified Skill.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SkillField {
    /// Declared name or its presence.
    Name,
    /// Normalized instruction body.
    Body,
    /// Matched local origin evidence.
    Origin,
}

/// One Skill outcome and the evidence available on each side.
#[derive(Debug)]
pub struct SkillChange<'a> {
    /// Outcome of the comparison.
    pub change: Change,
    /// Baseline record, if present.
    pub before: Option<&'a SkillState>,
    /// Current record, with origin withheld when the association cannot be compared.
    pub after: Option<Cow<'a, SkillState>>,
    /// Fields with a confirmed change.
    pub fields: Vec<SkillField>,
}

impl SkillChange<'_> {
    /// Manifest identity and best current display name, or the baseline name.
    pub fn skill(&self) -> Option<&SkillState> {
        self.after.as_deref().or(self.before)
    }
}

/// A change to a supported MCP declaration.
#[derive(Debug)]
pub enum McpSetting {
    /// An existing MCP comparison result.
    Declaration(ChangeKind),
    /// The explicit enabled value changed while effective enablement did not.
    EnabledDeclaration,
    /// Presence of the deny list changed.
    DenyList,
}

/// One MCP server outcome in a fixed source.
#[derive(Debug)]
pub struct McpChange<'a> {
    /// The assistant whose configuration declared the server.
    pub source: Format,
    /// Declared server identity in that source.
    pub name: &'a str,
    /// Outcome of the comparison.
    pub change: Change,
    /// Baseline server, if present.
    pub before: Option<&'a Server>,
    /// Current server, if observed.
    pub after: Option<&'a Server>,
    /// Confirmed setting and tool rule changes.
    pub settings: Vec<McpSetting>,
}

/// Result of comparing a finding identity.
#[derive(Debug)]
pub struct FindingDelta<'a> {
    /// Stable identity.
    pub finding: &'a FindingKey,
    /// Current physical line for a new instruction finding, if available.
    pub line: Option<usize>,
}

/// Deterministic changes and coverage for a baseline and current observation.
///
/// ```compile_fail,E0616
/// use zorki_core::environment::Changes;
///
/// fn clear_results(changes: &mut Changes<'_>) {
///     changes.skills.clear();
/// }
/// ```
#[derive(Debug)]
pub struct Changes<'a> {
    /// Skills ordered by source and relative path.
    skills: Vec<SkillChange<'a>>,
    /// Servers ordered by source and name.
    mcp: Vec<McpChange<'a>>,
    /// Findings newly observed in the current ruleset.
    new_findings: Vec<FindingDelta<'a>>,
    /// Findings no longer observed under known coverage.
    no_longer_observed: Vec<FindingDelta<'a>>,
    /// Whether the ruleset versions could be compared.
    findings_comparable: bool,
    /// Coverage gaps affecting this comparison.
    gaps: Cow<'a, [Gap]>,
    /// Whether the current collection had complete coverage of its own scope.
    current_complete: bool,
    /// Count of current reviewed Skill bodies.
    bodies_reviewed: usize,
    /// Skill location outcomes, baseline and current.
    locations: (&'a [LocationState], &'a [LocationState]),
    /// MCP source outcomes, baseline and current.
    sources: (
        &'a std::collections::BTreeMap<Format, McpState>,
        &'a std::collections::BTreeMap<Format, McpState>,
    ),
    /// Lock-file availability, baseline and current.
    lock: (Presence, Presence),
    /// Additional Skill and script comparisons for the package profile.
    packages: Option<PackageChanges<'a>>,
}

impl<'a> Changes<'a> {
    /// Skills ordered by source and relative path.
    pub fn skills(&self) -> &[SkillChange<'a>] {
        &self.skills
    }

    /// Servers ordered by source and name.
    pub fn mcp(&self) -> &[McpChange<'a>] {
        &self.mcp
    }

    /// Findings newly observed in the current ruleset.
    pub fn new_findings(&self) -> &[FindingDelta<'a>] {
        &self.new_findings
    }

    /// Findings no longer observed under known coverage.
    pub fn no_longer_observed(&self) -> &[FindingDelta<'a>] {
        &self.no_longer_observed
    }

    /// Whether the ruleset versions could be compared.
    pub const fn findings_comparable(&self) -> bool {
        self.findings_comparable
    }

    /// Coverage gaps affecting this comparison.
    pub fn gaps(&self) -> &[Gap] {
        &self.gaps
    }

    /// Whether the current collection had complete coverage of its own scope.
    pub const fn current_complete(&self) -> bool {
        self.current_complete
    }

    /// Count of current reviewed Skill bodies.
    pub const fn bodies_reviewed(&self) -> usize {
        self.bodies_reviewed
    }

    /// Skill location outcomes, baseline and current.
    pub const fn locations(&self) -> (&'a [LocationState], &'a [LocationState]) {
        self.locations
    }

    /// MCP source outcomes, baseline and current.
    pub const fn sources(
        &self,
    ) -> (
        &'a std::collections::BTreeMap<Format, McpState>,
        &'a std::collections::BTreeMap<Format, McpState>,
    ) {
        self.sources
    }

    /// Lock-file availability, baseline and current.
    pub const fn lock(&self) -> (Presence, Presence) {
        self.lock
    }

    /// Additional Skill and script comparisons for the package profile.
    pub const fn packages(&self) -> Option<&PackageChanges<'a>> {
        self.packages.as_ref()
    }

    /// Scoped exceptions affecting the comparison, including transitions outside coverage.
    pub fn inspection_exceptions(&self) -> impl Iterator<Item = InspectionRecord<'_>> {
        self.gaps.iter().map(Gap::inspection_record)
    }

    /// Whether comparison is incomplete.
    pub fn partial(&self) -> bool {
        !self.gaps.is_empty()
            || !self.findings_comparable
            || self.packages.as_ref().is_some_and(|packages| {
                !packages.code_comparable() || !packages.manifest_comparable()
            })
    }

    /// Count Skill and server objects once for the requested outcome.
    pub fn count(&self, kind: Change) -> usize {
        let skills = match &self.packages {
            Some(packages) => packages
                .skills()
                .iter()
                .filter(|skill| skill.change == kind)
                .count(),
            None => self
                .skills
                .iter()
                .filter(|skill| skill.change == kind)
                .count(),
        };
        skills
            + self
                .mcp
                .iter()
                .filter(|server| server.change == kind)
                .count()
    }
}

impl Baseline {
    /// Compare a current capture using this baseline's fingerprint salt.
    ///
    /// # Errors
    /// The capture must use the same fingerprint context and baseline profile.
    pub fn compare<'a>(&'a self, current: &'a Observation) -> Result<Changes<'a>, BaselineError> {
        if self.salt() != current.salt {
            return Err(BaselineError::FingerprintContext);
        }
        if self.packages().is_some() != current.packages.is_some() {
            return Err(BaselineError::Profile);
        }
        let before = self.projection();
        let now = &current.projection;
        let mut gaps = Cow::Borrowed(current.gaps.as_slice());
        let sources = SourceComparison::between(before, current, &mut gaps);
        if !current.reviewed_links.is_empty() {
            for skill in &before.skills {
                let Some(folder) = skill.id.directory() else {
                    continue;
                };
                if ancestors(folder).any(|ancestor| {
                    let link = (&skill.id.source, ancestor);
                    current
                        .reviewed_links
                        .binary_search_by(|candidate| {
                            (&candidate.source, candidate.relative_path.as_str()).cmp(&link)
                        })
                        .is_ok()
                }) {
                    gaps.to_mut().push(Gap::new(
                        Area::Skills(
                            skill.id.source.clone(),
                            Some(skill.id.relative_path.to_string()),
                        ),
                        InspectionKind::SkillEntry,
                        Reason::SkillLink,
                    ));
                }
            }
        }
        let coverage = SkillCoverage::from_gaps(&gaps);
        let skills = compare_skills(&before.skills, &now.skills, &coverage, &sources);
        let mut mcp = Vec::new();
        for source in before
            .mcp
            .keys()
            .chain(now.mcp.keys())
            .copied()
            .collect::<BTreeSet<_>>()
        {
            compare_mcp(
                source,
                before.mcp.get(&source),
                now.mcp.get(&source),
                &mut mcp,
            );
        }

        let findings_comparable = self.versions().2 == RULESET;
        let mut new_findings = Vec::new();
        let mut no_longer_observed = Vec::new();
        if findings_comparable {
            let group_coverage = !gaps.iter().any(|gap| {
                matches!(
                    gap.area,
                    Area::Project | Area::Skills(..) | Area::Manifest(_)
                ) && gap.reason() != Reason::BaselineSourceNotChecked
            });
            let baseline_groups: BTreeSet<_> = before
                .findings
                .iter()
                .filter_map(|finding| match &finding.target {
                    FindingTarget::SameName { name, .. } => Some(name),
                    FindingTarget::Skill(_) => None,
                })
                .collect();
            for finding in &now.findings {
                if before.findings.binary_search(finding).is_ok() {
                    continue;
                }
                let comparable = match &finding.target {
                    FindingTarget::Skill(id) => !sources.first_checked(&id.source),
                    FindingTarget::SameName { name, members } => {
                        (group_coverage || !baseline_groups.contains(name))
                            && !members.iter().any(|id| sources.first_checked(&id.source))
                    }
                };
                if !comparable {
                    continue;
                }
                new_findings.push(FindingDelta {
                    finding,
                    line: current.lines.get(finding).copied(),
                });
            }
            for finding in &before.findings {
                if now.findings.binary_search(finding).is_ok() {
                    continue;
                }
                let covered = match &finding.target {
                    FindingTarget::Skill(id) => match find_skill(&now.skills, id) {
                        Some(skill) => skill.body.is_some(),
                        None => coverage.covers_absence(id),
                    },
                    FindingTarget::SameName { name, .. } => {
                        group_coverage && !sources.group_expanded(name)
                    }
                };
                if covered {
                    no_longer_observed.push(FindingDelta {
                        finding,
                        line: None,
                    });
                }
            }
        }

        let packages = self.packages().zip(current.packages.as_ref()).map(
            |(before_packages, current_packages)| {
                before_packages.compare(
                    current_packages,
                    (&before.skills, &now.skills),
                    &skills,
                    &sources,
                    &mut gaps,
                )
            },
        );
        Ok(Changes {
            skills,
            mcp,
            new_findings,
            no_longer_observed,
            findings_comparable,
            gaps,
            current_complete: current.gaps.is_empty(),
            bodies_reviewed: current.bodies_reviewed,
            locations: (&before.locations, &now.locations),
            sources: (&before.mcp, &now.mcp),
            lock: (before.lock, now.lock),
            packages,
        })
    }
}

pub(super) fn find_skill<'a>(skills: &'a [SkillState], id: &SkillId) -> Option<&'a SkillState> {
    skills
        .binary_search_by(|skill| skill.id.cmp(id))
        .ok()
        .map(|position| &skills[position])
}

#[derive(Default)]
struct SkillCoverage<'a> {
    project_unavailable: bool,
    unavailable_locations: BTreeSet<&'a SourceId>,
    unavailable_entries: BTreeSet<(&'a SourceId, &'a str)>,
    unavailable_names: BTreeSet<(&'a SourceId, &'a str)>,
}

impl<'a> SkillCoverage<'a> {
    fn from_gaps(gaps: &'a [Gap]) -> Self {
        let mut coverage = Self::default();
        for gap in gaps {
            let entry = match &gap.area {
                Area::Project => {
                    coverage.project_unavailable = true;
                    continue;
                }
                Area::Skills(source, None) => {
                    if gap.reason() != Reason::BaselineSourceNotChecked {
                        coverage.unavailable_locations.insert(source);
                    }
                    continue;
                }
                Area::Skills(source, Some(path)) => (source, path.as_str()),
                Area::Manifest(skill) => (&skill.source, skill.relative_path.as_str()),
                _ => continue,
            };
            coverage.unavailable_entries.insert(entry);
            if matches!(
                gap.reason(),
                Reason::SkillMetadata | Reason::Body(SkipReason::Input(_))
            ) {
                coverage.unavailable_names.insert(entry);
            }
        }
        coverage
    }

    fn covers_absence(&self, id: &SkillId) -> bool {
        !(self.project_unavailable && id.source.scope == Scope::Project
            || self.unavailable_locations.contains(&id.source)
            || ancestors(id.relative_path.as_str())
                .any(|path| self.unavailable_entries.contains(&(&id.source, path))))
    }

    fn name_known(&self, id: &SkillId) -> bool {
        !self
            .unavailable_names
            .contains(&(&id.source, id.relative_path.as_str()))
    }
}

fn ancestors(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(path), |path| {
        path.rsplit_once('/').map(|(parent, _)| parent)
    })
}

fn compare_skills<'a>(
    before: &'a [SkillState],
    now: &'a [SkillState],
    coverage: &SkillCoverage<'_>,
    sources: &SourceComparison<'_>,
) -> Vec<SkillChange<'a>> {
    let ids: BTreeSet<_> = before.iter().chain(now).map(|skill| &skill.id).collect();
    ids.into_iter()
        .filter_map(|id| {
            let before = find_skill(before, id);
            let after = find_skill(now, id);
            let origin_covered = after.is_none_or(|skill| sources.origin_covered(before, skill));
            let mut fields = Vec::new();
            let change = match (before, after) {
                (None, Some(_)) => sources.addition(&id.source),
                (Some(_), None) => {
                    if coverage.covers_absence(id) {
                        Change::Removed
                    } else {
                        Change::Unknown
                    }
                }
                (Some(old), Some(new)) => {
                    let name_known = coverage.name_known(id);
                    if name_known && old.declared_name != new.declared_name {
                        fields.push(SkillField::Name);
                    }
                    if new.body.is_some() && old.body != new.body {
                        fields.push(SkillField::Body);
                    }
                    if origin_covered
                        && (new.origin.is_some() || new.origin_absent)
                        && old.origin != new.origin
                    {
                        fields.push(SkillField::Origin);
                    }
                    if !fields.is_empty() {
                        Change::Modified
                    } else if new.body.is_none() || !name_known {
                        Change::Unknown
                    } else {
                        return None;
                    }
                }
                (None, None) => return None,
            };
            Some(SkillChange {
                change,
                before,
                after: after.map(|skill| skill.for_comparison(origin_covered)),
                fields,
            })
        })
        .collect()
}

fn compare_mcp<'a>(
    source: Format,
    before: Option<&'a McpState>,
    after: Option<&'a McpState>,
    changes: &mut Vec<McpChange<'a>>,
) {
    let names = before
        .into_iter()
        .chain(after)
        .flat_map(|source| source.servers.keys())
        .collect::<BTreeSet<_>>();
    for name in names {
        let old = before.and_then(|source| source.servers.get(name));
        let new = after.and_then(|source| source.servers.get(name));
        let mut settings = Vec::new();
        let change = match (old, new) {
            (None, Some(_)) => Change::Added,
            (Some(_), None) => {
                if after.is_some_and(|source| source.presence != Presence::Unknown) {
                    Change::Removed
                } else {
                    Change::Unknown
                }
            }
            (Some(old), Some(new)) => {
                settings.extend(
                    crate::diff::compare_server(old, new)
                        .into_iter()
                        .map(McpSetting::Declaration),
                );
                if old.declared_enabled() == new.declared_enabled() && old.enabled != new.enabled {
                    settings.push(McpSetting::EnabledDeclaration);
                }
                if old.has_deny_list != new.has_deny_list {
                    settings.push(McpSetting::DenyList);
                }
                if settings.is_empty() {
                    continue;
                }
                Change::Modified
            }
            (None, None) => continue,
        };
        changes.push(McpChange {
            source,
            name,
            change,
            before: old,
            after: new,
            settings,
        });
    }
}
