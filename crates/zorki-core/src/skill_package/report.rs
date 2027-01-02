use std::collections::BTreeMap;

use crate::base::{ArtifactIdRef, Language, SkillId};
use crate::coverage::{
    CodeCoverage, InspectionKind, InspectionOutcome, InspectionReason, InspectionRecord,
    InspectionTarget, Problem, SkipReason,
};
use crate::evidence::{
    Capability, CapabilityEvidence, CapabilityObservation, CodeEvidence, CodeLocation, CodeMatch,
    CodeObservation, Lines, TextEvidence,
};

use super::{OutsideCode, PackageFiles, Script, ScriptOutcome};

#[derive(Debug, Eq, PartialEq)]
struct CodeIndex {
    file: usize,
    evidence: usize,
}

#[derive(Debug, Eq, PartialEq)]
struct Sources {
    capability: Capability,
    text: TextEvidence,
    code: Vec<CodeIndex>,
    ambiguous: Vec<CodeIndex>,
}

/// Script evidence for one capability before it joins the text evidence.
#[derive(Default)]
struct CodeSources {
    observed: Vec<CodeIndex>,
    ambiguous: Vec<CodeIndex>,
}

/// Read-only view of the evidence for one capability in one Skill.
#[derive(Debug)]
pub struct CapabilitySources<'a> {
    /// The category shared by text and code analyzers.
    pub capability: Capability,
    /// Direct and example evidence or the reason text is unknown.
    pub text: TextEvidence,
    /// Completeness of the package inspection, independent of any match.
    pub code_coverage: CodeCoverage,
    skill: &'a SkillId,
    files: &'a [Script],
    code: &'a [CodeIndex],
    ambiguous: &'a [CodeIndex],
}

impl<'a> CapabilitySources<'a> {
    /// Whether text or code supplied an observation. Ambiguous candidates do not.
    pub const fn is_observed(&self) -> bool {
        !self.code.is_empty()
            || !matches!(self.text, TextEvidence::Absent | TextEvidence::Unknown(_))
    }

    /// Classify a code match independently of script coverage.
    pub const fn code_match(&self) -> CodeMatch {
        if !self.code.is_empty() {
            return CodeMatch::Observed;
        }
        if !self.ambiguous.is_empty() {
            return CodeMatch::Ambiguous;
        }
        match self.code_coverage {
            CodeCoverage::Complete => CodeMatch::Absent,
            CodeCoverage::NoSupportedScripts => CodeMatch::NoSupportedScripts,
            CodeCoverage::Limited | CodeCoverage::Partial => CodeMatch::Unknown,
        }
    }

    /// Resolve file and evidence positions in immutable package storage. Only an
    /// ambiguous match returns candidates.
    pub fn code_locations(&self) -> impl ExactSizeIterator<Item = CodeLocation<'a>> + '_ {
        self.code_evidence().map(|(script, evidence)| CodeLocation {
            path: script.display_label(),
            lines: evidence.lines,
        })
    }

    /// Resolve matches to logical file identities and independent line coordinates.
    /// Only an ambiguous match returns candidates.
    pub fn code_observations(&self) -> impl ExactSizeIterator<Item = CodeObservation<'a>> + '_ {
        self.code_evidence()
            .map(|(script, evidence)| CodeObservation {
                artifact: ScriptEntry {
                    skill: self.skill,
                    script,
                }
                .artifact(),
                capability: evidence.capability,
                lines: evidence.lines,
            })
    }

    fn code_evidence(&self) -> impl ExactSizeIterator<Item = (&'a Script, &'a CodeEvidence)> + '_ {
        let candidates = self.code.is_empty();
        let matches = if candidates {
            self.ambiguous
        } else {
            self.code
        };
        matches.iter().map(move |index| {
            let script = &self.files[index.file];
            // Indices are created only while enumerating inspected scripts below.
            let ScriptOutcome::Inspected(review) = &script.outcome else {
                unreachable!("code evidence belongs to an inspected script");
            };
            let evidence = if candidates {
                &review.ambiguous
            } else {
                &review.evidence
            };
            (script, &evidence[index.evidence])
        })
    }
}

/// Aggregate counts for a requested package review.
#[derive(Debug, Default, Eq, PartialEq)]
pub struct PackageSummary {
    /// Scripts where analysis started, including partial parses.
    pub inspected: usize,
    /// Inspected scripts with incomplete analysis.
    pub incomplete: usize,
    /// Scripts skipped before analysis.
    pub skipped: usize,
    /// Direct resource files with unsupported extensions.
    pub unsupported: usize,
    /// Direct files that can contain code and have no analyzer.
    pub unanalyzed: usize,
    /// Nested directories outside inspection scope.
    pub nested: usize,
    /// Skills with a missing optional scripts directory.
    pub absent: usize,
    /// Skills with an empty scripts directory.
    pub empty: usize,
    /// Skills whose package inputs could not be enumerated.
    pub unavailable: usize,
    /// Entries outside scripts that can contain code, identified by name only.
    pub outside: usize,
    /// Skills with an incomplete listing of names outside scripts.
    pub outside_incomplete: usize,
    code_skills: [usize; Capability::ALL.len()],
    ambiguous_pairs: usize,
}

impl PackageSummary {
    /// Number of Skill and capability pairs with code evidence.
    pub fn observed_pairs(&self) -> usize {
        self.code_skills.iter().sum()
    }

    /// Number of Skill and capability pairs with only ambiguous code candidates.
    pub const fn ambiguous_pairs(&self) -> usize {
        self.ambiguous_pairs
    }

    /// Number of distinct Skills with code evidence, for each category.
    pub fn code_skills(&self) -> impl Iterator<Item = (Capability, usize)> + '_ {
        Capability::ALL.into_iter().zip(self.code_skills)
    }

    /// Whether any script or package input could not be fully inspected.
    pub const fn is_partial(&self) -> bool {
        self.incomplete != 0
            || self.skipped != 0
            || self.unavailable != 0
            || self.outside_incomplete != 0
    }

    /// Whether possible code was left outside the inspection scope.
    pub const fn is_limited(&self) -> bool {
        self.unanalyzed != 0 || self.nested != 0 || self.outside != 0
    }

    /// Whether at least one script was analyzed through to completion.
    pub const fn has_complete_scripts(&self) -> bool {
        self.inspected > self.incomplete
    }
}

/// A direct entry and its logical identity when the entry can identify a file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScriptEntry<'a> {
    skill: &'a SkillId,
    script: &'a Script,
}

impl<'a> ScriptEntry<'a> {
    /// The original label and analysis outcome.
    pub const fn script(self) -> &'a Script {
        self.script
    }

    /// Terminal outcome of static analysis for this direct entry.
    pub fn inspection_record(self) -> InspectionRecord<'a> {
        let artifact = self.artifact();
        let language = match &self.script.outcome {
            ScriptOutcome::Inspected(review) => Some(review.language),
            ScriptOutcome::Skipped(_) => artifact.and_then(|artifact| {
                artifact
                    .relative_path()
                    .strip_prefix("scripts/")
                    .and_then(Language::from_filename)
            }),
            _ => None,
        };
        InspectionRecord::new(
            artifact.map_or(
                InspectionTarget::UnidentifiedScript(self.skill),
                InspectionTarget::Artifact,
            ),
            InspectionKind::ScriptAnalysis(language),
            self.script.outcome.inspection_outcome(),
        )
    }

    /// An identity for named file inputs, including inputs skipped before analysis.
    pub fn artifact(self) -> Option<ArtifactIdRef<'a>> {
        match self.script.outcome {
            ScriptOutcome::Nested => None,
            _ => ArtifactIdRef::script(self.skill, self.script.relative_path()?),
        }
    }
}

/// Owned script and evidence projection for one independently observed Skill.
#[derive(Debug, Eq, PartialEq)]
pub struct PackageReport {
    /// Manifest identity, independent of the display name.
    skill: SkillId,
    body: Result<(), SkipReason>,
    text: Result<(), SkipReason>,
    files: PackageFiles,
    outside: Option<OutsideCode>,
    coverage: CodeCoverage,
    directory: InspectionOutcome,
    sources: Vec<Sources>,
}

impl PackageReport {
    /// Identity of the manifest reviewed for this package.
    pub const fn skill(&self) -> &SkillId {
        &self.skill
    }

    /// Logical identity of the package manifest.
    pub const fn manifest_id(&self) -> ArtifactIdRef<'_> {
        ArtifactIdRef::manifest(&self.skill)
    }

    /// Direct entries and their logical identities in collector order.
    pub fn script_entries(&self) -> impl ExactSizeIterator<Item = ScriptEntry<'_>> {
        self.files.entries().iter().map(|script| ScriptEntry {
            skill: &self.skill,
            script,
        })
    }

    /// Whether all direct names were enumerated, independently of file reads.
    pub fn directory_inspection(&self) -> InspectionRecord<'_> {
        InspectionRecord::new(
            InspectionTarget::ScriptDirectory(&self.skill),
            InspectionKind::ScriptDirectory,
            self.directory,
        )
    }

    /// Names of possible code outside scripts, or `None` when they were not requested.
    pub const fn outside(&self) -> Option<&OutsideCode> {
        self.outside.as_ref()
    }

    /// The script checks and any requested listing outside scripts.
    pub fn inspection_records(&self) -> impl Iterator<Item = InspectionRecord<'_>> {
        std::iter::once(self.directory_inspection())
            .chain(self.script_entries().map(ScriptEntry::inspection_record))
            .chain(self.outside.iter().map(|outside| {
                InspectionRecord::new(
                    InspectionTarget::Package(&self.skill),
                    InspectionKind::PackageNames,
                    outside.inspection_outcome(),
                )
            }))
    }

    /// The checked directory and script outcomes.
    pub const fn files(&self) -> &PackageFiles {
        &self.files
    }

    /// Whether this Skill's instruction body was reviewed, or why it was unavailable.
    pub const fn body_status(&self) -> Result<(), SkipReason> {
        self.body
    }

    /// Code coverage even when there were no observations.
    pub const fn code_coverage(&self) -> CodeCoverage {
        self.coverage
    }

    /// Borrow the manifest and script evidence for one capability.
    ///
    /// Text and code retain separate coverage even for categories without
    /// matches. Use [`Self::matched_capabilities`] to iterate over categories
    /// with evidence.
    pub fn sources(&self, capability: Capability) -> CapabilitySources<'_> {
        self.view(
            capability,
            self.sources
                .iter()
                .find(|source| source.capability == capability),
        )
    }

    /// Categories with a text or code observation or an ambiguous code
    /// candidate, in category order. [`CapabilitySources::is_observed`]
    /// separates the two.
    pub fn matched_capabilities(&self) -> impl ExactSizeIterator<Item = CapabilitySources<'_>> {
        self.sources
            .iter()
            .map(|source| self.view(source.capability, Some(source)))
    }

    fn view<'a>(
        &'a self,
        capability: Capability,
        source: Option<&'a Sources>,
    ) -> CapabilitySources<'a> {
        CapabilitySources {
            capability,
            text: source.map_or_else(|| text_evidence(self.text, [None; 2]), |source| source.text),
            code_coverage: self.coverage,
            skill: &self.skill,
            files: self.files.entries(),
            code: source.map_or(&[], |source| &source.code),
            ambiguous: source.map_or(&[], |source| &source.ambiguous),
        }
    }
}

/// Requested script review, which may contain zero observed packages.
#[derive(Debug, Eq, PartialEq)]
pub struct PackageReview {
    packages: Vec<PackageReport>,
    summary: PackageSummary,
}

impl PackageReview {
    pub(crate) fn new() -> Self {
        Self {
            packages: Vec::new(),
            summary: PackageSummary::default(),
        }
    }

    /// Package reports in manifest discovery order.
    pub fn packages(&self) -> &[PackageReport] {
        &self.packages
    }

    /// Counts computed with the package evidence.
    pub const fn summary(&self) -> &PackageSummary {
        &self.summary
    }

    /// Script collection and analysis checks for the reviewed packages.
    pub fn inspection_records(&self) -> impl Iterator<Item = InspectionRecord<'_>> {
        self.packages
            .iter()
            .flat_map(PackageReport::inspection_records)
    }

    pub(crate) fn record(
        &mut self,
        skill: SkillId,
        body: Result<(), SkipReason>,
        text_status: Result<(), SkipReason>,
        manifest: &[CapabilityObservation],
        mut files: PackageFiles,
    ) {
        if let PackageFiles::Listed(entries) = &mut files {
            for script in entries {
                if script
                    .relative_path()
                    .is_some_and(|path| ArtifactIdRef::script(&skill, path).is_none())
                {
                    *script = Script::unavailable_name();
                }
            }
        }
        let mut text = [[None; 2]; Capability::ALL.len()];
        for item in manifest {
            let slot = match item.kind {
                CapabilityEvidence::Instruction => 0,
                CapabilityEvidence::ShellExample => 1,
            };
            text[item.capability as usize][slot] = Some(Lines {
                first: item.line,
                additional: item.additional_lines,
            });
        }
        let mut code: [CodeSources; Capability::ALL.len()] =
            std::array::from_fn(|_| CodeSources::default());
        let directory = directory_outcome(&files);
        let coverage = collect_code(&files, directory, &mut self.summary, &mut code);
        let sources = Capability::ALL
            .into_iter()
            .zip(text)
            .zip(code)
            .filter_map(|((capability, text), code)| {
                let observed = !code.observed.is_empty();
                let ambiguous = !observed && !code.ambiguous.is_empty();
                self.summary.code_skills[capability as usize] += usize::from(observed);
                self.summary.ambiguous_pairs += usize::from(ambiguous);
                (observed || ambiguous || text.iter().any(Option::is_some)).then(|| Sources {
                    capability,
                    text: text_evidence(text_status, text),
                    code: code.observed,
                    ambiguous: code.ambiguous,
                })
            })
            .collect();
        self.packages.push(PackageReport {
            skill,
            body,
            text: text_status,
            files,
            outside: None,
            coverage,
            directory,
            sources,
        });
    }

    /// Attach the names outside scripts to the single package of a selected review.
    pub(crate) fn record_outside(&mut self, outside: OutsideCode) {
        if let Some(package) = self.packages.first_mut() {
            record_listing(package, &mut self.summary, outside);
        }
    }

    pub(crate) fn record_listings(&mut self, mut listings: BTreeMap<SkillId, OutsideCode>) {
        for package in &mut self.packages {
            if let Some(outside) = listings.remove(&package.skill) {
                record_listing(package, &mut self.summary, outside);
            }
        }
    }
}

fn record_listing(
    package: &mut PackageReport,
    summary: &mut PackageSummary,
    mut outside: OutsideCode,
) {
    outside.normalize();
    summary.outside += outside.entries().len();
    summary.outside_incomplete += usize::from(outside.issue().is_some());
    if outside.issue().is_some() {
        package.coverage = CodeCoverage::Partial;
    } else if !outside.entries().is_empty() && package.coverage != CodeCoverage::Partial {
        package.coverage = CodeCoverage::Limited;
    }
    package.outside = Some(outside);
}

fn directory_outcome(files: &PackageFiles) -> InspectionOutcome {
    use InspectionOutcome as Outcome;
    use InspectionReason as Reason;

    match files {
        PackageFiles::Absent => Outcome::Completed,
        PackageFiles::Listed(entries)
            if entries.iter().any(|entry| entry.relative_path().is_none()) =>
        {
            Outcome::Partial(Reason::Script(Problem::UnavailableName))
        }
        PackageFiles::Listed(_) => Outcome::Completed,
        PackageFiles::ManifestUnavailable => Reason::ManifestUnavailable.incomplete(),
        PackageFiles::Skipped(issue) => Reason::Input(*issue).incomplete(),
    }
}

fn collect_code(
    files: &PackageFiles,
    directory: InspectionOutcome,
    summary: &mut PackageSummary,
    code: &mut [CodeSources; Capability::ALL.len()],
) -> CodeCoverage {
    let entries = match files {
        PackageFiles::Absent => {
            summary.absent += 1;
            return CodeCoverage::NoSupportedScripts;
        }
        PackageFiles::ManifestUnavailable | PackageFiles::Skipped(_) => {
            summary.unavailable += 1;
            return CodeCoverage::Partial;
        }
        PackageFiles::Listed(entries) => entries,
    };
    summary.empty += usize::from(entries.is_empty());
    let mut inspected = false;
    let mut limited = false;
    let mut partial = directory.is_incomplete();
    for (file, script) in entries.iter().enumerate() {
        let outcome = script.outcome.inspection_outcome();
        partial |= outcome.is_incomplete();
        limited |= script.outcome.limits_code_coverage();
        match &script.outcome {
            ScriptOutcome::Inspected(review) => {
                inspected = true;
                summary.inspected += 1;
                summary.incomplete += usize::from(outcome.is_incomplete());
                for (evidence, item) in review.evidence.iter().enumerate() {
                    code[item.capability as usize]
                        .observed
                        .push(CodeIndex { file, evidence });
                }
                for (evidence, item) in review.ambiguous.iter().enumerate() {
                    code[item.capability as usize]
                        .ambiguous
                        .push(CodeIndex { file, evidence });
                }
            }
            ScriptOutcome::Skipped(_) => summary.skipped += 1,
            ScriptOutcome::Unsupported => summary.unsupported += 1,
            ScriptOutcome::UnanalyzedCode => summary.unanalyzed += 1,
            ScriptOutcome::Nested => summary.nested += 1,
        }
    }
    if partial {
        CodeCoverage::Partial
    } else if limited {
        CodeCoverage::Limited
    } else if inspected {
        CodeCoverage::Complete
    } else {
        CodeCoverage::NoSupportedScripts
    }
}

fn text_evidence(
    status: Result<(), SkipReason>,
    [instruction, example]: [Option<Lines>; 2],
) -> TextEvidence {
    if let Err(reason) = status {
        return TextEvidence::Unknown(reason);
    }
    match (instruction, example) {
        (None, None) => TextEvidence::Absent,
        (None, Some(example)) => TextEvidence::ExampleOnly(example),
        (Some(instruction), None) => TextEvidence::Direct(instruction),
        (Some(instruction), Some(example)) => TextEvidence::DirectAndExample {
            instruction,
            example,
        },
    }
}
