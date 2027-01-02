mod options;
mod report;

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::Arc;

use sha2::Digest;

use crate::analysis::ManifestPlan;
use crate::base::{Fingerprint, InputIssue, Salt, Scope, SkillId, SourceId};
use crate::coverage::{CoverageGapTarget, InspectionKind, ManifestCapabilityCoverage};
use crate::evidence::ManifestAnalysis;
use crate::inventory::metadata::{Header, Manifest};
use crate::inventory::{
    Inventory, ProjectScope, Resources, ReviewInput, Skill, SkillLocation, build_inventory,
    inspect_manifest,
};
use crate::skill_package::{OutsideCode, PackageFiles, PackageReview};

use crate::coverage::{CoverageGap, SkipReason};
use crate::evidence::{CapabilityObservation, ComparisonStatus, Finding};
pub use options::{AnalysisOptions, CapabilityMode};
pub use report::{CapabilityCounts, Inspection, ReviewReport};

/// A link whose text matched an independently reviewed directory.
#[derive(Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ReviewedLink {
    /// Location containing the link.
    pub source: SourceId,
    /// Relative path of the link itself.
    pub relative_path: String,
}

struct ManifestReview {
    id: SkillId,
    body: Result<BodyEvidence, SkipReason>,
}

struct BodyEvidence {
    fingerprint: BodyKey,
    analysis: ManifestAnalysis,
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum BodyKey {
    Transient(u64),
    Stable(Fingerprint),
}

enum FingerprintMode {
    Transient(RandomState),
    Stable(Salt),
}

/// Collect transient evidence while the application reads each manifest once.
///
/// Finishing the review drops the private fingerprints and returns only
/// findings, comparisons and coverage. The builder retains no source bytes.
pub struct ReviewBuilder {
    plan: ManifestPlan,
    fingerprints: FingerprintMode,
    batch: Arc<()>,
    manifests: Vec<ManifestReview>,
}

impl Default for ReviewBuilder {
    fn default() -> Self {
        Self::new(AnalysisOptions::default())
    }
}

impl ReviewBuilder {
    /// Collect manifest evidence with fingerprints private to this review.
    pub fn new(options: AnalysisOptions) -> Self {
        Self::with_fingerprints(
            options.manifest_capabilities,
            FingerprintMode::Transient(RandomState::new()),
        )
    }

    pub(crate) fn for_baseline(capabilities: CapabilityMode, salt: Salt) -> Self {
        Self::with_fingerprints(capabilities, FingerprintMode::Stable(salt))
    }

    fn with_fingerprints(capabilities: CapabilityMode, fingerprints: FingerprintMode) -> Self {
        Self {
            plan: ManifestPlan::new(capabilities),
            fingerprints,
            batch: Arc::new(()),
            manifests: Vec::new(),
        }
    }

    pub(crate) fn persistent_fingerprint(&self, skill: &Skill) -> Option<Fingerprint> {
        match self.body(skill).ok()?.fingerprint {
            BodyKey::Transient(_) => None,
            BodyKey::Stable(fingerprint) => Some(fingerprint),
        }
    }

    /// Whether this observation supplied a usable body to this builder.
    pub fn body_reviewed(&self, skill: &Skill) -> bool {
        self.body(skill).is_ok()
    }

    /// Inspect metadata and review the body from the same bounded input.
    pub fn inspect_skill(
        &mut self,
        id: SkillId,
        folder: String,
        input: Result<&[u8], InputIssue>,
        resources: Resources,
    ) -> Skill {
        let manifest = Manifest::new(input);
        let manifest = manifest.as_ref().map_err(|issue| *issue);
        let input = ReviewInput::new(&self.batch, self.manifests.len());
        self.manifests.push(ManifestReview {
            id: id.clone(),
            body: self.review_body(manifest),
        });
        let mut skill = inspect_manifest(id, folder, manifest, resources);
        skill.review_input = Some(input);
        skill
    }

    /// Finish review for the inventory and optionally include collected package inputs.
    ///
    /// Use `None` for text-only review. Pass a map keyed by manifest identity to
    /// request package evidence. A missing entry for an observed Skill leaves script
    /// coverage partial. Inputs outside the inventory are outside scope.
    pub fn finish(
        self,
        inventory: &Inventory,
        mut reviewed_links: Vec<ReviewedLink>,
        mut package_inputs: Option<BTreeMap<SkillId, PackageFiles>>,
    ) -> ReviewReport {
        reviewed_links.sort_unstable();
        reviewed_links.dedup();
        let links: BTreeSet<_> = reviewed_links
            .iter()
            .map(|link| (&link.source, link.relative_path.as_str()))
            .collect();
        let manifest_capability_status = if self.plan.analyzes_capabilities() {
            Ok(())
        } else {
            Err(SkipReason::ManifestCapabilitiesNotChecked)
        };
        let mut report = ReviewReport {
            skills: inventory.skill_count(),
            bodies_reviewed: 0,
            completed_bodies: Vec::new(),
            gaps: Vec::new(),
            reviewed_links: Vec::new(),
            capabilities: Vec::new(),
            manifest_capabilities: ManifestCapabilityCoverage::new(
                manifest_capability_status.is_ok(),
                package_inputs.is_some(),
            ),
            findings: Vec::new(),
            comparisons: Vec::with_capacity(inventory.same_names().len()),
            packages: package_inputs.as_ref().map(|_| PackageReview::new()),
            capability_counts: Default::default(),
        };

        if let ProjectScope::Unavailable(issue) = inventory.project() {
            report.gaps.push(CoverageGap {
                target: CoverageGapTarget::Project,
                reason: SkipReason::Input(*issue),
                operation: InspectionKind::Project,
            });
        }
        for location in inventory.inputs().groups() {
            if let Err(issue) = location.status
                && issue != InputIssue::Missing
                && !matches!(
                    (location.source.scope, inventory.project()),
                    (Scope::Project, ProjectScope::Unavailable(_))
                )
            {
                report.gaps.push(CoverageGap {
                    target: CoverageGapTarget::Source(location.source.clone(), None),
                    reason: SkipReason::Input(issue),
                    operation: InspectionKind::SkillDiscovery,
                });
            }
            for notice in &location.notices {
                if notice.issue == InputIssue::Link
                    && notice
                        .relative_path
                        .as_deref()
                        .is_some_and(|path| links.contains(&(&location.source, path)))
                {
                    continue;
                }
                if notice.affects_skill_identity
                    || notice
                        .relative_path
                        .as_deref()
                        .is_some_and(|path| path.ends_with("/SKILL.md"))
                {
                    report.gaps.push(CoverageGap {
                        target: CoverageGapTarget::Source(
                            location.source.clone(),
                            notice.relative_path.clone(),
                        ),
                        reason: SkipReason::Input(notice.issue),
                        operation: InspectionKind::SkillEntry,
                    });
                }
            }
            for skill in &location.skills {
                let begin = report.capabilities.len();
                let body = self.body(skill);
                match body {
                    Ok(body) => {
                        report.completed_bodies.push(skill.id().clone());
                        if report.manifest_capabilities_enabled() {
                            report.capabilities.extend(body.analysis.capabilities().map(
                                |(capability, kind, lines)| CapabilityObservation {
                                    capability,
                                    skill: skill.id().clone(),
                                    kind,
                                    line: lines.first,
                                    additional_lines: lines.additional,
                                },
                            ));
                        }
                        report.findings.extend(body.analysis.findings().map(
                            |(rule, line, additional)| {
                                Finding::instruction(
                                    rule,
                                    skill.name().to_owned(),
                                    skill.id().clone(),
                                    line,
                                    additional,
                                )
                            },
                        ));
                    }
                    Err(reason) => report.gaps.push(CoverageGap {
                        target: CoverageGapTarget::Manifest(skill.id().clone()),
                        reason,
                        operation: InspectionKind::ManifestBody,
                    }),
                }
                if let Some((packages, inputs)) =
                    report.packages.as_mut().zip(package_inputs.as_mut())
                {
                    let body = body.map(|_| ());
                    let text = body.and(manifest_capability_status);
                    if let Err(reason @ SkipReason::ManifestCapabilitiesNotChecked) = text {
                        report.gaps.push(CoverageGap {
                            target: CoverageGapTarget::Manifest(skill.id().clone()),
                            reason,
                            operation: InspectionKind::ManifestCapabilities,
                        });
                    }
                    let files = inputs
                        .remove(skill.id())
                        .unwrap_or(PackageFiles::Skipped(InputIssue::NotChecked));
                    packages.record(
                        skill.id().clone(),
                        body,
                        text,
                        &report.capabilities[begin..],
                        files,
                    );
                }
            }
        }
        for group in inventory.same_names() {
            let comparison = ManifestPlan::compare(&group.name, &group.skills, |id| {
                let skill = inventory.inputs().skill(id)?;
                self.body(skill).ok().map(|body| body.fingerprint)
            });
            if comparison.status() == ComparisonStatus::Different {
                report.findings.push(Finding::same_name(
                    group.name.clone(),
                    report.comparisons.len(),
                ));
            }
            report.comparisons.push(comparison);
        }
        report.findings.sort_by(|left, right| {
            (left.rule().priority, left.rule_id(), left.name())
                .cmp(&(right.rule().priority, right.rule_id(), right.name()))
                .then_with(|| {
                    left.evidence()
                        .instruction_location()
                        .cmp(&right.evidence().instruction_location())
                })
        });
        report.capabilities.sort_unstable_by(|left, right| {
            (left.capability, &left.skill, left.kind).cmp(&(
                right.capability,
                &right.skill,
                right.kind,
            ))
        });
        report.bodies_reviewed = report.completed_bodies.len();
        report.reviewed_links = reviewed_links;
        report.count_capabilities();
        report
    }

    /// Finish a package review with the name-only listings collected for its Skills.
    ///
    /// The maps are keyed by manifest identity. A listing limits code coverage
    /// per Skill and an incomplete listing makes it partial. Omit unrequested
    /// listings. This selection makes no shared-link matches.
    pub fn finish_with_package_listings(
        self,
        inventory: &Inventory,
        files: BTreeMap<SkillId, PackageFiles>,
        listings: BTreeMap<SkillId, OutsideCode>,
    ) -> ReviewReport {
        let mut report = self.finish(inventory, Vec::new(), Some(files));
        if let Some(packages) = &mut report.packages {
            packages.record_listings(listings);
        }
        report
    }

    /// Finalize a review for the single manifest already submitted with `inspect_skill`.
    ///
    /// `outside` holds the names of possible code outside `scripts/`. These
    /// entries limit code coverage, and an incomplete listing makes it partial.
    pub fn finish_selected(
        self,
        mut skill: Skill,
        files: PackageFiles,
        outside: OutsideCode,
    ) -> Inspection {
        let id = skill.id().clone();
        let name = skill.name().to_owned();
        let metadata = skill.take_selected_metadata();
        let inventory = build_inventory(
            Vec::new(),
            ProjectScope::NotChecked,
            vec![SkillLocation {
                source: id.source.clone(),
                label: ".".into(),
                status: Ok(()),
                skills: vec![skill],
                notices: Vec::new(),
            }],
            None,
        );
        let mut report = self.finish(&inventory, Vec::new(), Some(BTreeMap::from([(id, files)])));
        if let Some(packages) = &mut report.packages {
            packages.record_outside(outside);
        }
        Inspection {
            name,
            metadata,
            report,
        }
    }

    fn review_body(
        &self,
        manifest: Result<&Manifest<'_>, InputIssue>,
    ) -> Result<BodyEvidence, SkipReason> {
        let manifest = manifest.map_err(SkipReason::Input)?;
        let text = std::str::from_utf8(manifest.bytes).map_err(|_| SkipReason::InvalidUtf8)?;
        let start = match manifest.header {
            Header::Missing => 0,
            Header::Unclosed => return Err(SkipReason::UnclosedFrontmatter),
            Header::Delimited { body_start, .. } => body_start,
        };
        let body = &text[start..];
        let first_line = text[..start].bytes().filter(|byte| *byte == b'\n').count() + 1;
        Ok(BodyEvidence {
            fingerprint: self.fingerprint(body),
            analysis: self.plan.analyze(body, first_line),
        })
    }

    fn fingerprint(&self, body: &str) -> BodyKey {
        match &self.fingerprints {
            FingerprintMode::Transient(state) => {
                let mut hash = state.build_hasher();
                write_normalized(body, |bytes| hash.write(bytes));
                BodyKey::Transient(hash.finish())
            }
            FingerprintMode::Stable(salt) => {
                let mut hash = salt.body_hasher();
                write_normalized(body, |bytes| hash.update(bytes));
                BodyKey::Stable(Fingerprint(hash.finalize().into()))
            }
        }
    }

    fn body(&self, skill: &Skill) -> Result<&BodyEvidence, SkipReason> {
        let index = skill
            .review_input
            .as_ref()
            .and_then(|input| input.index_for(&self.batch))
            .ok_or(SkipReason::NotReviewed)?;
        let manifest = self
            .manifests
            .get(index)
            .filter(|manifest| &manifest.id == skill.id())
            .ok_or(SkipReason::NotReviewed)?;
        manifest.body.as_ref().map_err(|reason| *reason)
    }
}

fn write_normalized(body: &str, mut write: impl FnMut(&[u8])) {
    // Keep LF and CRLF equivalent while preserving the final line terminator.
    for line in body.split_inclusive('\n') {
        if let Some(content) = line.strip_suffix('\n') {
            write(content.strip_suffix('\r').unwrap_or(content).as_bytes());
            write(b"\n");
        } else {
            write(line.as_bytes());
        }
    }
}
