use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fmt;
use std::path::Path;

use zorki_core::coverage::Coverage;
use zorki_core::inventory::{
    InputIssue, Inventory, Notice, ProjectScope, Scope, SkillId, SkillLocation, SourceId,
    build_inventory,
};
use zorki_core::mcp::{Format, Report, Source, Warning, scan};
use zorki_core::skill_package::{OutsideCode, PackageFiles};
use zorki_core::skill_review::{ReviewBuilder, ReviewReport};

use super::super::locations::{SkillGroup, open_relative};
use super::super::packages::ScriptScanner;
use super::super::registry::{PROJECT_CONFIGURATIONS, project_skill_groups};
use super::super::selected::{MANIFEST, inspect_manifest};
use super::super::shared::{MAX_ENTRIES, MAX_TOTAL_BYTES, UNCHECKED_RESOURCES};
use super::{manifest, visit_candidates};
use crate::discovery::outside;
use crate::local_fs::{Directory, Identity, ReadBudget};

pub(crate) struct ProjectReport {
    pub(crate) inventory: Inventory,
    pub(crate) review: ReviewReport,
    pub(crate) configurations: Vec<McpInput>,
}

#[derive(Default)]
pub(crate) struct McpCounts {
    pub(crate) checked: usize,
    pub(crate) declarations: usize,
    pub(crate) unavailable: usize,
    pub(crate) warnings: usize,
    transport_gaps: usize,
}

impl ProjectReport {
    pub(crate) fn mcp_counts(&self) -> McpCounts {
        let mut counts = McpCounts::default();
        for input in &self.configurations {
            match &input.result {
                Ok(report) => {
                    let snapshot = report.after();
                    counts.checked += 1;
                    counts.declarations += snapshot.servers.len();
                    counts.warnings += snapshot.warnings.len();
                    counts.transport_gaps += snapshot
                        .warnings
                        .iter()
                        .filter(|warning| {
                            !matches!(
                                warning,
                                Warning::OtherTopLevelSettings | Warning::OtherServerSettings(_)
                            )
                        })
                        .count();
                }
                Err(McpIssue::Input(InputIssue::Missing)) => {}
                Err(_) => counts.unavailable += 1,
            }
        }
        counts
    }

    pub(crate) fn coverage(&self, mcp: &McpCounts) -> Coverage {
        if mcp.unavailable > 0 || mcp.transport_gaps > 0 {
            Coverage::Partial
        } else {
            self.review.coverage()
        }
    }
}

pub(crate) struct McpInput {
    pub(crate) path: &'static str,
    pub(crate) format: Format,
    pub(crate) result: Result<Report, McpIssue>,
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
    listings: BTreeMap<SkillId, OutsideCode>,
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
    let configurations = PROJECT_CONFIGURATIONS
        .into_iter()
        .map(|(path, format)| read_configuration(&root, path, format, &mut budget))
        .collect();
    packages_started();
    let mut locations = vec![root_location];
    locations.extend(project_skill_groups().map(|group| skills.group(&root, group, &mut budget)));
    // Keep the repository-wide name listing behind all fixed sources and
    // attribute nested selected packages to their own reviews.
    if root_manifest_read {
        skills.inspect_package(&SkillId::selected_package(), &root, &mut budget);
    }

    let inventory = build_inventory(Vec::new(), ProjectScope::Selected, locations, None);
    let review =
        skills
            .builder
            .finish_with_package_listings(&inventory, skills.files, skills.listings);
    Ok(ProjectReport {
        inventory,
        review,
        configurations,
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
                    .push(inspect_manifest(&mut self.builder, &bytes));
                (location, true)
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
        match directory.identity() {
            Ok(identity) => {
                self.selected.insert(identity);
            }
            Err(issue) => record_notice(location, folder.into(), issue),
        }
        if readable {
            self.inspect_package(skill.id(), &directory, budget);
        } else {
            self.files
                .insert(skill.id().clone(), PackageFiles::ManifestUnavailable);
        }
        location.skills.push(skill);
    }

    fn inspect_package(&mut self, id: &SkillId, directory: &Directory, budget: &mut ReadBudget) {
        let files = match budget.charge_entries(1) {
            Ok(()) => self.scanner.inspect(directory, budget),
            Err(issue) => PackageFiles::Skipped(issue),
        };
        // Nested locations cannot contain another registered project Skill
        // inside them. Only the selected root can overlap another selection.
        let listing = if id.source == SourceId::SELECTED_PACKAGE {
            outside::collect_excluding(directory, budget, &self.selected)
        } else {
            outside::collect(directory, budget)
        };
        self.files.insert(id.clone(), files);
        self.listings.insert(id.clone(), listing);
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
        .and_then(|bytes| scan(Source::new(format, path, &bytes)).map_err(|_| McpIssue::Invalid));
    McpInput {
        path,
        format,
        result,
    }
}
