use std::ffi::OsStr;

use zorki_core::inventory::SourceKind;

use super::locations::{SkillGroup, SkillScope};

pub(super) const SKILLS: &[SkillGroup] = &[SkillGroup {
    scope: SkillScope::UserAndProject,
    kind: SourceKind::Shared,
    path: ".agents/skills",
    nested: &[],
}];

pub(super) const MAX_ENTRIES: usize = 4096;
pub(super) const MAX_TOTAL_BYTES: usize = 16 * 1024 * 1024;

pub(super) fn safe_segment(segment: &OsStr) -> Option<&str> {
    segment
        .to_str()
        .filter(|name| !name.contains(['\\', ':']) && !name.is_empty())
}

pub(super) const UNCHECKED_RESOURCES: zorki_core::inventory::Resources =
    zorki_core::inventory::Resources {
        scripts: Err(zorki_core::inventory::InputIssue::NotChecked),
        references: Err(zorki_core::inventory::InputIssue::NotChecked),
        assets: Err(zorki_core::inventory::InputIssue::NotChecked),
    };
