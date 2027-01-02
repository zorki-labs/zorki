mod coverage;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fmt;
use std::path::Path;

use zorki_core::coverage::Coverage;
use zorki_core::evidence::{Capability, CodeMatch, TextEvidence};
use zorki_core::inventory::{
    InputIssue, Inventory, Notice, ProjectScope, Scope, SkillId, SkillLocation, SourceId,
    build_inventory,
};
use zorki_core::mcp::{Format, Source, Transport, Warning, scan};
use zorki_core::skill_package::{OutsideCode, PackageFiles};
use zorki_core::skill_review::{ReviewBuilder, ReviewReport};

use super::super::locations::{SkillGroup, open_relative};
use super::super::packages::{ScriptScanner, open_verified_package};
use super::super::registry::{PROJECT_CONFIGURATIONS, project_skill_groups};
use super::super::selected::{MANIFEST, inspect_manifest};
use super::super::shared::{MAX_ENTRIES, MAX_TOTAL_BYTES, UNCHECKED_RESOURCES};
use super::{manifest, visit_candidates};
use crate::discovery::metadata_warning_count;
use crate::discovery::outside;
use crate::local_fs::{Directory, Identity, ReadBudget};
use coverage::{GapCounts, GapReason};

pub(crate) struct ProjectReport {
    pub(crate) inventory: Inventory,
    pub(crate) review: ReviewReport,
    pub(crate) configurations: Vec<McpInput>,
    pub(crate) summary: ProjectSummary,
}

pub(crate) struct ProjectSummary {
    pub(crate) coverage: Coverage,
    pub(crate) skills: usize,
    pub(crate) reviewed: usize,
    pub(crate) scripts_inspected: usize,
    pub(crate) script_directories_unavailable: usize,
    pub(crate) findings: usize,
    pub(crate) skill_gaps: usize,
    pub(crate) metadata_warnings: usize,
    pub(crate) gaps: GapCounts,
    pub(crate) capabilities: CapabilityCounts,
    pub(crate) mcp: McpCounts,
}

#[derive(Default)]
pub(crate) struct CapabilityCounts {
    pub(crate) observed: usize,
    by_category: [usize; Capability::ALL.len()],
    pub(crate) text: usize,
    pub(crate) code: usize,
    pub(crate) ambiguous: usize,
}

impl CapabilityCounts {
    pub(crate) fn categories(&self) -> impl Iterator<Item = (Capability, usize)> + '_ {
        Capability::ALL
            .into_iter()
            .zip(self.by_category)
            .filter(|&(_, count)| count != 0)
    }
}

#[derive(Default)]
pub(crate) struct McpCounts {
    pub(crate) parsed: usize,
    pub(crate) declarations: usize,
    pub(crate) unavailable: usize,
    pub(crate) warnings: usize,
}

#[derive(Clone, Copy)]
pub(crate) enum ProjectResult {
    Empty,
    Complete,
    Limited,
    Partial,
}

impl ProjectSummary {
    fn new(inventory: &Inventory, review: &ReviewReport, configurations: &[McpInput]) -> Self {
        let mut capabilities = CapabilityCounts::default();
        for sources in review
            .packages()
            .into_iter()
            .flat_map(|packages| packages.packages())
            .flat_map(|package| package.matched_capabilities())
        {
            if sources.is_observed() {
                capabilities.observed += 1;
                capabilities.by_category[sources.capability as usize] += 1;
            }
            capabilities.text += usize::from(!matches!(
                sources.text,
                TextEvidence::Absent | TextEvidence::Unknown(_)
            ));
            match sources.code_match() {
                CodeMatch::Observed => capabilities.code += 1,
                CodeMatch::Ambiguous => capabilities.ambiguous += 1,
                _ => {}
            }
        }

        let mut gaps = GapCounts::from_review(review);
        let skill_gaps = gaps.total();
        let mcp = McpCounts::new(configurations, &mut gaps);
        let coverage = if gaps.total() > skill_gaps {
            Coverage::Partial
        } else {
            review.coverage()
        };
        let packages = review.packages().map(|packages| packages.summary());
        Self {
            coverage,
            skills: review.skill_count(),
            reviewed: review.bodies_reviewed(),
            scripts_inspected: packages.map_or(0, |summary| summary.inspected),
            script_directories_unavailable: packages.map_or(0, |summary| summary.unavailable),
            findings: review.findings().len(),
            skill_gaps: review.gaps().len(),
            metadata_warnings: metadata_warning_count(inventory),
            gaps,
            capabilities,
            mcp,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.coverage == Coverage::Complete && self.skills == 0 && self.mcp.parsed == 0
    }

    pub(crate) fn result(&self) -> ProjectResult {
        match self.coverage {
            Coverage::Complete if self.is_empty() => ProjectResult::Empty,
            Coverage::Complete => ProjectResult::Complete,
            Coverage::Limited => ProjectResult::Limited,
            Coverage::Partial => ProjectResult::Partial,
        }
    }
}

impl McpCounts {
    fn new(configurations: &[McpInput], gaps: &mut GapCounts) -> Self {
        let mut counts = Self::default();
        for input in configurations {
            match &input.result {
                Ok(declarations) => {
                    counts.parsed += 1;
                    counts.declarations += declarations.servers.len();
                    counts.warnings += declarations.warnings.len();
                    for warning in &declarations.warnings {
                        match warning {
                            Warning::OtherTopLevelSettings | Warning::OtherServerSettings(_) => {}
                            _ => gaps.add(GapReason::McpTransport),
                        }
                    }
                }
                Err(McpIssue::Input(InputIssue::Missing)) => {}
                Err(issue) => {
                    counts.unavailable += 1;
                    gaps.add(match issue {
                        McpIssue::Input(issue) => GapReason::from(*issue),
                        McpIssue::Invalid => GapReason::InvalidMcp,
                    });
                }
            }
        }
        counts
    }
}

pub(crate) struct McpInput {
    pub(crate) path: &'static str,
    pub(crate) format: Format,
    pub(crate) result: Result<McpDeclarations, McpIssue>,
}

#[derive(Debug)]
pub(crate) struct McpDeclarations {
    pub(crate) servers: Vec<(String, Transport)>,
    pub(crate) warnings: Vec<Warning>,
}

#[derive(Debug)]
pub(crate) enum McpIssue {
    Input(InputIssue),
    Invalid,
}

impl fmt::Display for McpIssue {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Input(issue) => issue.fmt(out),
            Self::Invalid => out.write_str("Invalid MCP configuration"),
        }
    }
}

#[derive(Default)]
struct SkillCheck {
    builder: ReviewBuilder,
    scanner: ScriptScanner,
    files: BTreeMap<SkillId, PackageFiles>,
    listing_parents: BTreeMap<SourceId, Directory>,
    pending_listings: BTreeMap<SkillId, Result<Identity, InputIssue>>,
    selected: BTreeSet<Identity>,
}

pub(crate) fn check(
    path: &Path,
    packages_started: impl FnOnce(),
) -> Result<ProjectReport, InputIssue> {
    let root = Directory::open(path)?;
    #[cfg(unix)]
    root.check_search()?;
    let mut budget = ReadBudget::new(MAX_ENTRIES, MAX_TOTAL_BYTES);
    budget.charge_entries(1)?;

    let mut skills = SkillCheck::default();
    let (root_location, root_manifest_read) = skills.root_manifest(&root, &mut budget);
    let configurations: Vec<_> = PROJECT_CONFIGURATIONS
        .into_iter()
        .map(|(path, format)| read_configuration(&root, path, format, &mut budget))
        .collect();
    packages_started();
    let mut locations = vec![root_location];
    locations.extend(project_skill_groups().map(|group| skills.group(&root, group, &mut budget)));
    if root_manifest_read {
        skills.inspect_scripts(&SkillId::selected_package(), &root, &mut budget);
    }

    // Spend the remaining entries on auxiliary names only after all fixed
    // sources and supported scripts have had a chance to use the budget.
    let listings = skills.list_packages(&root, root_manifest_read, &mut budget);
    let inventory = build_inventory(Vec::new(), ProjectScope::Selected, locations, None);
    let review = skills
        .builder
        .finish_with_package_listings(&inventory, skills.files, listings);
    let summary = ProjectSummary::new(&inventory, &review, &configurations);
    Ok(ProjectReport {
        inventory,
        review,
        configurations,
        summary,
    })
}

impl SkillCheck {
    fn root_manifest(
        &mut self,
        root: &Directory,
        budget: &mut ReadBudget,
    ) -> (SkillLocation, bool) {
        let mut location = location(SourceId::SELECTED_PACKAGE, ".".into(), Ok(()));
        let input = budget
            .charge_entries(1)
            .and_then(|()| root.read(OsStr::new(MANIFEST), budget));
        match input {
            Ok(bytes) => {
                location
                    .skills
                    .push(inspect_manifest(&mut self.builder, Ok(&bytes)));
                (location, true)
            }
            Err(InputIssue::FileLimit) => {
                let skill = inspect_manifest(&mut self.builder, Err(InputIssue::FileLimit));
                self.files
                    .insert(skill.id().clone(), PackageFiles::ManifestUnavailable);
                location.skills.push(skill);
                (location, false)
            }
            Err(InputIssue::Missing) => (location, false),
            Err(issue) => {
                record_notice(&mut location, MANIFEST.into(), issue);
                (location, false)
            }
        }
    }

    fn group(
        &mut self,
        root: &Directory,
        group: &SkillGroup,
        budget: &mut ReadBudget,
    ) -> SkillLocation {
        let directory = budget
            .charge_entries(group.path.split('/').count())
            .and_then(|()| open_relative(root, group.path));
        let mut location = location(
            SourceId::fixed(Scope::Project, group.kind),
            group.path.into(),
            directory.as_ref().map(|_| ()).map_err(|issue| *issue),
        );
        if let Ok(directory) = directory {
            visit_candidates(
                &directory,
                group.nested,
                &mut location,
                budget,
                |parent, folder, location, budget| self.candidate(parent, folder, location, budget),
            );
            if !location.skills.is_empty() {
                self.listing_parents
                    .insert(location.source.clone(), directory);
            }
        }
        location
    }

    fn candidate(
        &mut self,
        parent: &Directory,
        folder: &str,
        location: &mut SkillLocation,
        budget: &mut ReadBudget,
    ) {
        if let Err(issue) = budget.charge_entries(1) {
            record_notice(location, format!("{folder}/{MANIFEST}"), issue);
            return;
        }
        let Some(manifest::Candidate {
            directory,
            id,
            bytes,
        }) = manifest::read_candidate(parent, folder, location, budget)
        else {
            return;
        };
        let readable = bytes.is_ok();
        let skill = self.builder.inspect_skill(
            id,
            folder.into(),
            bytes.as_deref().map_err(|issue| *issue),
            UNCHECKED_RESOURCES,
        );
        drop(bytes);
        let identity = directory.identity();
        match identity {
            Ok(identity) => {
                self.selected.insert(identity);
            }
            Err(issue) => record_notice(location, folder.into(), issue),
        }
        if readable {
            self.inspect_scripts(skill.id(), &directory, budget);
            self.pending_listings.insert(skill.id().clone(), identity);
        } else {
            self.files
                .insert(skill.id().clone(), PackageFiles::ManifestUnavailable);
        }
        location.skills.push(skill);
    }

    fn inspect_scripts(&mut self, id: &SkillId, directory: &Directory, budget: &mut ReadBudget) {
        let files = match budget.charge_entries(1) {
            Ok(()) => self.scanner.inspect(directory, budget),
            Err(issue) => PackageFiles::Skipped(issue),
        };
        self.files.insert(id.clone(), files);
    }

    fn list_packages(
        &self,
        root: &Directory,
        root_manifest_read: bool,
        budget: &mut ReadBudget,
    ) -> BTreeMap<SkillId, OutsideCode> {
        let mut listings = BTreeMap::new();
        for (id, identity) in &self.pending_listings {
            let reopened = (*identity).and_then(|identity| {
                let parent = self
                    .listing_parents
                    .get(&id.source)
                    .ok_or(InputIssue::Unavailable)?;
                let path = id.directory().ok_or(InputIssue::UnsafeEntry)?;
                budget.charge_entries(path.split('/').count())?;
                open_verified_package(parent, path, identity)
            });
            let listing = match reopened {
                Ok(directory) => outside::collect(&directory, budget),
                Err(issue) => {
                    let mut listing = OutsideCode::default();
                    listing.interrupt(issue);
                    listing
                }
            };
            listings.insert(id.clone(), listing);
        }
        if root_manifest_read {
            // The root may contain another selected package. Exclude its
            // identity rather than relying on the spelling of the path.
            let listing = outside::collect_excluding(root, budget, &self.selected);
            listings.insert(SkillId::selected_package(), listing);
        }
        listings
    }
}

fn location(source: SourceId, label: String, status: Result<(), InputIssue>) -> SkillLocation {
    SkillLocation {
        source,
        label,
        status,
        skills: Vec::new(),
        notices: Vec::new(),
    }
}

fn record_notice(location: &mut SkillLocation, path: String, issue: InputIssue) {
    location.notices.push(Notice {
        relative_path: Some(path),
        issue,
        affects_skill_identity: true,
    });
}

fn read_configuration(
    root: &Directory,
    path: &'static str,
    format: Format,
    budget: &mut ReadBudget,
) -> McpInput {
    let result = budget
        .charge_entries(path.split('/').count())
        .and_then(|()| match path.rsplit_once('/') {
            Some((parent, name)) => open_relative(root, parent)?.read(OsStr::new(name), budget),
            None => root.read(OsStr::new(path), budget),
        })
        .map_err(McpIssue::Input)
        .and_then(|bytes| McpDeclarations::from_bytes(path, format, &bytes));
    McpInput {
        path,
        format,
        result,
    }
}

impl McpDeclarations {
    fn from_bytes(path: &str, format: Format, bytes: &[u8]) -> Result<Self, McpIssue> {
        let snapshot = scan(Source::new(format, path, bytes))
            .map_err(|_| McpIssue::Invalid)?
            .into_after();
        Ok(Self {
            servers: snapshot
                .servers
                .into_iter()
                .map(|(name, server)| (name, server.transport))
                .collect(),
            warnings: snapshot.warnings,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_mcp_projection_keeps_warnings_and_drops_tool_names() {
        let input = br#"
[mcp_servers.synthetic]
command = "SYNTHETIC_LAUNCHER"
enabled_tools = ["SYNTHETIC_LISTED"]
disabled_tools = ["SYNTHETIC_EXCLUDED"]
[mcp_servers.incomplete]
"#;
        let declarations =
            McpDeclarations::from_bytes(".codex/config.toml", Format::CodexToml, input).unwrap();
        assert_eq!(
            declarations.servers[1],
            ("synthetic".into(), Transport::Stdio)
        );
        assert!(
            declarations
                .warnings
                .contains(&Warning::MissingTransport("incomplete".into()))
        );
        assert!(!format!("{declarations:?}").contains("SYNTHETIC_"));
    }
}
