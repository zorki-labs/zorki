use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

use zorki_core::inventory::{InputIssue, Inventory, Notice, Scope, Skill, SkillLocation, SourceId};
use zorki_core::skill_review::ReviewedLink;

use super::super::plan::DiscoveryPlan;
use super::super::registry::skill_location;
use crate::local_fs::{Directory, ReadBudget};

const MAX_LINK_BYTES: usize = 4096;

pub(in crate::discovery) struct ReviewLinks {
    home: Option<PathBuf>,
    custom: BTreeMap<&'static str, PathBuf>,
    project: Option<PathBuf>,
}

impl ReviewLinks {
    pub(in crate::discovery) fn new(plan: &DiscoveryPlan) -> Self {
        let home = plan.home.as_deref();
        Self {
            home: opened_path(home),
            custom: plan
                .override_roots
                .iter()
                .filter_map(|&root| {
                    let path = root.resolve(home, plan.overrides.get(root));
                    opened_path(path.as_deref()).map(|path| (root.variable, path))
                })
                .collect(),
            project: opened_path(
                plan.project
                    .as_ref()
                    .and_then(|project| project.path.as_deref().ok()),
            ),
        }
    }

    pub(in crate::discovery) fn needs_parent(&self, location: &SkillLocation) -> bool {
        has_directory_links(location)
    }

    pub(in crate::discovery) fn resolve(
        &self,
        inventory: &Inventory,
        body_reviewed: impl Fn(&Skill) -> bool,
        parents: &BTreeMap<SourceId, Directory>,
        budget: &mut ReadBudget,
    ) -> Vec<ReviewedLink> {
        if !budget.has_bytes() || !inventory.inputs().groups().iter().any(has_directory_links) {
            return Vec::new();
        }

        // Index only directory paths collected independently of any link text.
        // Repeated paths with different source identities are ambiguous.
        let mut candidates = BTreeMap::new();
        for location in inventory.inputs().groups() {
            let Some(base) = self.source_path(&location.source) else {
                continue;
            };
            for skill in &location.skills {
                let Some(relative) = skill.id().directory() else {
                    continue;
                };
                candidates
                    .entry(base.join(relative))
                    .and_modify(|unique| *unique = None)
                    .or_insert(Some(skill));
            }
        }

        let mut matches = Vec::new();
        let mut buffer = [0; MAX_LINK_BYTES];
        for location in inventory.inputs().groups() {
            let (Some(parent), Some(base)) = (
                parents.get(&location.source),
                self.source_path(&location.source),
            ) else {
                continue;
            };
            for name in location.notices.iter().filter_map(directory_link) {
                let Some(path) = parent
                    .read_link(OsStr::new(name), &mut buffer, budget)
                    .and_then(|target| match_path(&base, target))
                else {
                    continue;
                };
                if let Some(Some(skill)) = candidates.get(&path)
                    && body_reviewed(skill)
                {
                    matches.push(ReviewedLink {
                        source: location.source.clone(),
                        relative_path: name.to_owned(),
                    });
                }
            }
        }
        matches
    }

    fn source_path(&self, source: &SourceId) -> Option<PathBuf> {
        let root = match source.scope {
            Scope::User => &self.home,
            Scope::Project => &self.project,
        };
        let (group, child) = skill_location(source.kind)?;
        let root = match group.scope.override_root() {
            Some(override_root) => self.custom.get(override_root.variable),
            None => root.as_ref(),
        };
        let root = root?;
        if let Some(anchor) = source.anchor() {
            return Some(root.join(anchor.as_str()));
        }
        let mut path = root.join(group.path);
        if let Some(child) = child {
            path.push(child);
        }
        Some(path)
    }
}

fn has_directory_links(location: &SkillLocation) -> bool {
    location
        .notices
        .iter()
        .any(|notice| directory_link(notice).is_some())
}

fn directory_link(notice: &Notice) -> Option<&str> {
    let path = notice.relative_path.as_deref()?;
    (notice.issue == InputIssue::Link && !path.contains('/')).then_some(path)
}

// Mirror the descriptor walk for roots selected independently of the links.
fn opened_path(path: Option<&Path>) -> Option<PathBuf> {
    let absolute = std::path::absolute(path?).ok()?;
    let mut result = PathBuf::from("/");
    for component in absolute.components() {
        match component {
            Component::Normal(segment) => result.push(segment),
            Component::ParentDir => {
                result.pop();
            }
            Component::RootDir | Component::CurDir => {}
            Component::Prefix(_) => return None,
        }
    }
    Some(result)
}

fn match_path(parent: &Path, target: &Path) -> Option<PathBuf> {
    let target = target.as_os_str().as_bytes();
    let (mut path, mut normal) = if target.starts_with(b"/") {
        (PathBuf::from("/"), true)
    } else {
        (parent.to_owned(), false)
    };
    let components = target.strip_prefix(b"/").unwrap_or(target);
    for segment in components.split(|byte| *byte == b'/') {
        match segment {
            b"" | b"." => return None,
            b".." if normal || !path.pop() => return None,
            b".." => {}
            segment => {
                path.push(OsStr::from_bytes(segment));
                normal = true;
            }
        }
    }
    Some(path)
}
