#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) mod baseline;
mod manifest;
pub(crate) mod project;
mod review;

use std::ffi::OsStr;

use zorki_core::inventory::{
    InputIssue, Inventory, Notice, ProjectScope, Scope, SkillLocation, SourceId, build_inventory,
};

use review::ReviewCapture;
pub(crate) use review::review;

use super::configuration;
use super::locations::{SkillDirectory, SkillGroup, UserRoots, borrow, open_relative};
use super::plan::DiscoveryPlan;
use super::shared::safe_segment;
use crate::local_fs::{Directory, Kind, ReadBudget};

struct Collection<'a, 'session> {
    review: Option<&'a mut ReviewCapture<'session>>,
    budget: ReadBudget,
}

pub(crate) fn collect(plan: &DiscoveryPlan) -> Inventory {
    collect_inventory(
        plan,
        &mut Collection {
            review: None,
            budget: plan.budget(),
        },
    )
}

fn collect_inventory(plan: &DiscoveryPlan, collection: &mut Collection<'_, '_>) -> Inventory {
    let roots = UserRoots::open(plan);
    let assistants = configuration::collect(plan.configurations, &roots, &mut collection.budget);
    let mut locations = Vec::new();
    for &group in &plan.user_skills {
        let (label, directory) = roots.skill_directory(plan.home.as_deref(), group);
        scan_group(
            group,
            Scope::User,
            label,
            directory,
            &mut locations,
            collection,
        );
    }

    let Some(project) = &plan.project else {
        return build_inventory(assistants, ProjectScope::UserOnly, locations, None);
    };
    let project_dir = project
        .path
        .as_deref()
        .map_err(|issue| *issue)
        .and_then(Directory::open);
    if let (Ok(project_dir), Ok(home_dir)) = (&project_dir, &roots.home) {
        match project_dir.same_as(home_dir) {
            Ok(true) => {
                return build_inventory(assistants, ProjectScope::SameAsHome, locations, None);
            }
            Ok(false) => {}
            Err(issue) => {
                return build_inventory(
                    assistants,
                    ProjectScope::Unavailable(issue),
                    locations,
                    None,
                );
            }
        }
    }
    let scope = match &project_dir {
        Ok(_) if project.explicit => ProjectScope::Selected,
        Ok(_) => ProjectScope::WorkingDirectory,
        Err(issue) => ProjectScope::Unavailable(*issue),
    };
    for &group in &project.skills {
        let directory = borrow(&project_dir).and_then(|dir| open_relative(dir, group.path));
        scan_group(
            group,
            Scope::Project,
            group.label(Scope::Project, false),
            directory,
            &mut locations,
            collection,
        );
    }
    let lock = project_dir.and_then(|directory| {
        directory.read(OsStr::new(project.lock_file), &mut collection.budget)
    });
    let lock_bytes = lock.as_deref().map_err(|issue| *issue);
    build_inventory(assistants, scope, locations, Some(lock_bytes))
}

fn scan_group(
    group: &SkillGroup,
    scope: Scope,
    label: String,
    directory: Result<Directory, InputIssue>,
    locations: &mut Vec<SkillLocation>,
    collection: &mut Collection<'_, '_>,
) {
    // Open nested sources through the same directory handle before scanning the parent.
    let nested: Vec<_> = group
        .nested
        .iter()
        .map(|child| {
            let opened = borrow(&directory).and_then(|dir| dir.child(OsStr::new(child.name)));
            (child.kind, format!("{label}/{}", child.name), opened)
        })
        .collect();
    locations.push(scan_location(
        SourceId::fixed(scope, group.kind),
        label,
        directory,
        group.nested,
        collection,
    ));
    for (kind, label, directory) in nested {
        locations.push(scan_location(
            SourceId::fixed(scope, kind),
            label,
            directory,
            &[],
            collection,
        ));
    }
}

fn scan_location(
    source: SourceId,
    label: String,
    directory: Result<Directory, InputIssue>,
    nested: &[SkillDirectory],
    collection: &mut Collection<'_, '_>,
) -> SkillLocation {
    let mut location = SkillLocation {
        source,
        label,
        status: directory.as_ref().map(|_| ()).map_err(|issue| *issue),
        skills: Vec::new(),
        notices: Vec::new(),
    };
    let Ok(directory) = directory else {
        return location;
    };
    let listed = visit_candidates(
        &directory,
        nested,
        &mut location,
        &mut collection.budget,
        |parent, folder, location, budget| {
            manifest::scan_skill(
                parent,
                folder,
                location,
                budget,
                collection.review.as_deref_mut(),
            );
        },
    );
    if listed
        && let Some(capture) = collection.review.as_deref_mut()
        && capture.needs_parent(&location)
    {
        capture.parents.insert(location.source.clone(), directory);
    }
    location
}

fn visit_candidates(
    directory: &Directory,
    nested: &[SkillDirectory],
    location: &mut SkillLocation,
    budget: &mut ReadBudget,
    mut scan_skill: impl FnMut(&Directory, &str, &mut SkillLocation, &mut ReadBudget),
) -> bool {
    let entries = match directory.entries(budget) {
        Ok(entries) => entries,
        Err(issue) => {
            location.notices.push(Notice {
                relative_path: None,
                issue,
                affects_skill_identity: true,
            });
            return false;
        }
    };

    for name in entries {
        if nested.iter().any(|child| name == child.name) {
            continue;
        }
        let Some(folder) = safe_segment(&name) else {
            location.notices.push(Notice {
                relative_path: None,
                issue: InputIssue::UnsafeEntry,
                affects_skill_identity: true,
            });
            continue;
        };
        match directory.kind(&name) {
            Ok(Kind::Directory) => scan_skill(directory, folder, location, budget),
            Ok(Kind::File) => {}
            Err(issue) => location.notices.push(Notice {
                relative_path: Some(folder.into()),
                issue,
                affects_skill_identity: true,
            }),
        }
    }
    true
}
