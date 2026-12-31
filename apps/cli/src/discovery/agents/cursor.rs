use zorki_core::inventory::SourceKind;
use zorki_core::mcp::Format;

use super::super::{
    configuration::{ConfigRoot, Configuration},
    locations::{SkillGroup, SkillScope},
};

pub(in crate::discovery) const CONFIG: Configuration = Configuration {
    id: "cursor",
    format: Format::CursorJson,
    filename: "mcp.json",
    label: "~/.cursor/mcp.json",
    root: ConfigRoot::UnderHome(".cursor"),
    extension: None,
};

pub(in crate::discovery) const SKILLS: &[SkillGroup] = &[SkillGroup {
    scope: SkillScope::UserAndProject,
    kind: SourceKind::Cursor,
    path: ".cursor/skills",
    nested: &[],
}];
