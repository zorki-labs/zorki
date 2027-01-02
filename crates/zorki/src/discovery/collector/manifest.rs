use std::ffi::OsStr;

use zorki_core::inventory::{
    InputIssue, Notice, RelativePath, Resources, SkillId, SkillLocation, inspect_skill,
};

use super::ReviewCapture;
use crate::discovery::shared::UNCHECKED_RESOURCES;
use crate::local_fs::{Directory, Kind, ReadBudget};

pub(super) struct Candidate {
    pub(super) directory: Directory,
    pub(super) id: SkillId,
    pub(super) bytes: Result<Vec<u8>, InputIssue>,
}

pub(super) fn read_candidate(
    parent: &Directory,
    folder: &str,
    location: &mut SkillLocation,
    budget: &mut ReadBudget,
) -> Option<Candidate> {
    let child = match parent.child(OsStr::new(folder)) {
        Ok(child) => child,
        Err(issue) => {
            location.notices.push(Notice {
                relative_path: Some(folder.into()),
                issue,
                affects_skill_identity: true,
            });
            return None;
        }
    };
    let manifest = OsStr::new("SKILL.md");
    let Ok(relative_path) = RelativePath::try_from(format!("{folder}/SKILL.md")) else {
        location.notices.push(Notice {
            relative_path: None,
            issue: InputIssue::UnsafeEntry,
            affects_skill_identity: true,
        });
        return None;
    };
    match child.kind(manifest) {
        Ok(Kind::File) => {}
        Err(InputIssue::Missing) => return None,
        Ok(Kind::Directory) => {
            location.notices.push(Notice {
                relative_path: Some(relative_path.to_string()),
                issue: InputIssue::UnsafeEntry,
                affects_skill_identity: false,
            });
            return None;
        }
        Err(issue) => {
            location.notices.push(Notice {
                relative_path: Some(relative_path.to_string()),
                issue,
                affects_skill_identity: true,
            });
            return None;
        }
    }
    let bytes = child.read(manifest, budget);
    if matches!(
        bytes,
        Err(InputIssue::Link | InputIssue::UnsafeEntry | InputIssue::Missing)
    ) {
        if let Err(issue) = bytes {
            location.notices.push(Notice {
                relative_path: Some(relative_path.to_string()),
                issue,
                affects_skill_identity: true,
            });
        }
        return None;
    }
    let id = SkillId {
        source: location.source.clone(),
        relative_path,
    };
    Some(Candidate {
        directory: child,
        id,
        bytes,
    })
}

pub(super) fn scan_skill(
    parent: &Directory,
    folder: &str,
    location: &mut SkillLocation,
    budget: &mut ReadBudget,
    mut review: Option<&mut ReviewCapture<'_>>,
) {
    let Some(Candidate {
        directory: child,
        id,
        bytes,
    }) = read_candidate(parent, folder, location, budget)
    else {
        return;
    };
    let input = bytes.as_deref().map_err(|issue| *issue);
    let skill = match review.as_deref_mut() {
        Some(capture) => {
            capture
                .manifests
                .inspect_skill(id, folder.into(), input, UNCHECKED_RESOURCES)
        }
        None => {
            let resources = Resources {
                scripts: count_scripts(&child, folder, &mut location.notices, budget),
                references: has_directory(&child, "references"),
                assets: has_directory(&child, "assets"),
            };
            inspect_skill(id, folder.into(), input, resources)
        }
    };
    if input.is_ok()
        && let Some(packages) = review.and_then(|capture| capture.packages.as_mut())
    {
        packages.track(&skill, &child);
    }
    location.skills.push(skill);
}

fn has_directory(parent: &Directory, name: &str) -> Result<bool, InputIssue> {
    match parent.kind(OsStr::new(name)) {
        Ok(Kind::Directory) => Ok(true),
        Err(InputIssue::Missing) => Ok(false),
        Ok(Kind::File) => Err(InputIssue::UnsafeEntry),
        Err(issue) => Err(issue),
    }
}

fn count_scripts(
    skill: &Directory,
    folder: &str,
    notices: &mut Vec<Notice>,
    budget: &mut ReadBudget,
) -> Result<usize, InputIssue> {
    let scripts = match skill.child(OsStr::new("scripts")) {
        Err(InputIssue::Missing) => return Ok(0),
        result => result?,
    };
    let mut count = 0;
    for name in scripts.entries(budget)? {
        match scripts.kind(&name) {
            Ok(Kind::File) => count += 1,
            Ok(Kind::Directory) => {}
            Err(issue @ (InputIssue::Link | InputIssue::UnsafeEntry)) => notices.push(Notice {
                relative_path: Some(format!("{folder}/scripts")),
                issue,
                affects_skill_identity: false,
            }),
            Err(issue) => return Err(issue),
        }
    }
    Ok(count)
}
