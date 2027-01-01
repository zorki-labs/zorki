use crate::base::{ArtifactIdRef, InputIssue, SkillId};
use crate::coverage::{
    BodyCoverage, Coverage, CoverageGap, InspectionKind, InspectionOutcome, InspectionRecord,
    InspectionTarget, ManifestCapabilityCoverage, SkipReason,
};
use crate::inventory::MetadataIssue;
use crate::skill_package::{PackageReport, PackageReview, PackageSummary};

use crate::evidence::{Capability, CapabilityEvidence, CapabilityObservation, Comparison, Finding};
use crate::rules::RULESET;

use super::ReviewedLink;

/// Distinct Skills observed per manifest capability.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CapabilityCounts {
    /// Skills with matching instructions or examples.
    pub skills: usize,
    /// Skills with at least one direct instruction.
    pub instructions: usize,
    /// Skills with at least one recognized example.
    pub examples: usize,
}

/// Typed result of one local Skill review.
///
/// ```compile_fail,E0616
/// use zorki_core::skill_review::ReviewReport;
///
/// fn overwrite_count(report: &mut ReviewReport) {
///     report.bodies_reviewed = 0;
/// }
/// ```
#[derive(Debug, Eq, PartialEq)]
pub struct ReviewReport {
    pub(super) completed_bodies: Vec<SkillId>,
    pub(crate) findings: Vec<Finding>,
    pub(crate) comparisons: Vec<Comparison>,
    /// Count of observed Skills, including unreadable manifests.
    pub(super) skills: usize,
    /// Count of reviewed instruction bodies.
    pub(crate) bodies_reviewed: usize,
    /// Inputs omitted from review coverage.
    pub(crate) gaps: Vec<CoverageGap>,
    /// Links accounted for by independently reviewed bodies.
    pub(crate) reviewed_links: Vec<ReviewedLink>,
    /// Described capabilities, in category, manifest and evidence order.
    pub(super) capabilities: Vec<CapabilityObservation>,
    pub(crate) manifest_capabilities: ManifestCapabilityCoverage,
    pub(crate) packages: Option<PackageReview>,
    pub(super) capability_counts: [CapabilityCounts; Capability::ALL.len()],
}

impl ReviewReport {
    /// Built-in ruleset used for this report.
    pub const fn ruleset(&self) -> &'static str {
        RULESET
    }

    /// Number of observed Skills, including unreadable manifests.
    pub const fn skill_count(&self) -> usize {
        self.skills
    }

    /// Number of successfully reviewed instruction bodies.
    pub const fn bodies_reviewed(&self) -> usize {
        self.bodies_reviewed
    }

    /// Inputs omitted from review coverage.
    pub fn gaps(&self) -> &[CoverageGap] {
        &self.gaps
    }

    /// Links accounted for by independently reviewed bodies.
    pub fn reviewed_links(&self) -> &[ReviewedLink] {
        &self.reviewed_links
    }

    /// Observations ordered by priority, rule, name and source location.
    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }

    /// One comparison per observed same-name group, in name order.
    pub fn comparisons(&self) -> &[Comparison] {
        &self.comparisons
    }

    /// Body, capability and package inspections, with scoped review exceptions.
    pub fn inspection_records(&self) -> impl Iterator<Item = InspectionRecord<'_>> {
        let bodies = self
            .completed_bodies
            .iter()
            .map(|skill| {
                InspectionRecord::new(
                    InspectionTarget::Artifact(ArtifactIdRef::manifest(skill)),
                    InspectionKind::ManifestBody,
                    InspectionOutcome::Completed,
                )
            })
            .chain(
                self.gaps
                    .iter()
                    .filter(|gap| gap.operation == InspectionKind::ManifestBody)
                    .map(CoverageGap::inspection_record),
            );
        bodies
            .flat_map(|body| self.manifest_capabilities.records(body))
            .chain(
                self.gaps
                    .iter()
                    .filter(|gap| {
                        !matches!(
                            gap.operation,
                            InspectionKind::ManifestBody | InspectionKind::ManifestCapabilities
                        )
                    })
                    .map(CoverageGap::inspection_record),
            )
            .chain(
                self.packages
                    .iter()
                    .flat_map(PackageReview::inspection_records),
            )
    }

    /// Completeness across the requested manifest and script inputs.
    pub fn coverage(&self) -> Coverage {
        let summary = self.packages.as_ref().map(PackageReview::summary);
        if !self.gaps.is_empty() || summary.is_some_and(PackageSummary::is_partial) {
            Coverage::Partial
        } else if summary.is_some_and(PackageSummary::is_limited) {
            Coverage::Limited
        } else {
            Coverage::Complete
        }
    }

    /// Manifest-body availability independent of script coverage.
    pub fn body_coverage(&self) -> BodyCoverage {
        if self.bodies_reviewed != 0 {
            BodyCoverage::Reviewed
        } else if self.gaps.is_empty() {
            BodyCoverage::Empty
        } else {
            BodyCoverage::Unavailable
        }
    }

    /// Package review, present even when requested review found zero packages.
    pub const fn packages(&self) -> Option<&PackageReview> {
        self.packages.as_ref()
    }

    /// Count of unresolved link gaps in the selected scope.
    pub fn unverified_links(&self) -> usize {
        self.gaps
            .iter()
            .filter(|gap| gap.reason == SkipReason::Input(InputIssue::Link))
            .count()
    }

    /// Whether manifest capability analysis was enabled for this invocation.
    pub const fn manifest_capabilities_enabled(&self) -> bool {
        matches!(
            self.manifest_capabilities,
            ManifestCapabilityCoverage::Analyze
        )
    }

    /// Described capabilities, in category, manifest and evidence order.
    ///
    /// When manifest capability analysis is skipped, this slice is empty.
    pub fn capabilities(&self) -> &[CapabilityObservation] {
        &self.capabilities
    }

    /// Counts in the same category order as the detailed manifest observations.
    ///
    /// Read `manifest_capabilities_enabled` before interpreting zero counts.
    pub fn capability_counts(&self) -> impl Iterator<Item = (Capability, CapabilityCounts)> + '_ {
        Capability::ALL.into_iter().zip(self.capability_counts)
    }

    pub(super) fn count_capabilities(&mut self) {
        for observations in self
            .capabilities
            .chunk_by(|a, b| a.capability == b.capability && a.skill == b.skill)
        {
            let counts = &mut self.capability_counts[observations[0].capability as usize];
            counts.skills += 1;
            for observation in observations {
                match observation.kind {
                    CapabilityEvidence::Instruction => counts.instructions += 1,
                    CapabilityEvidence::ShellExample => counts.examples += 1,
                }
            }
        }
    }
}

/// Read-only review of one explicitly selected Skill, with package-relative evidence.
///
/// [`ReviewBuilder::finish_selected`](super::ReviewBuilder::finish_selected)
/// combines a manifest submitted to that builder with the selected package's
/// script outcomes. Renderers borrow the results through [`Self::review`] or
/// [`Self::package`].
#[derive(Debug)]
pub struct Inspection {
    /// Projected display name of the selected Skill.
    pub(super) name: String,
    /// Metadata warnings, independent of body and script coverage.
    pub(super) metadata: Vec<MetadataIssue>,
    pub(super) report: ReviewReport,
}

impl Inspection {
    /// Projected display name of the selected Skill.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Metadata warnings, independent of body and script coverage.
    pub fn metadata(&self) -> &[MetadataIssue] {
        &self.metadata
    }

    /// Manifest and script review, using the same domain types as discovery review.
    pub const fn review(&self) -> &ReviewReport {
        &self.report
    }

    /// The selected package's outcomes and evidence.
    pub fn package(&self) -> &PackageReport {
        &self.packages().packages()[0]
    }

    /// Script and directory counts for this package.
    pub fn summary(&self) -> &PackageSummary {
        self.packages().summary()
    }

    fn packages(&self) -> &PackageReview {
        self.report
            .packages
            .as_ref()
            .expect("selected package review")
    }
}
