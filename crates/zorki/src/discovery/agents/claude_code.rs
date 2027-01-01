use zorki_core::inventory::SourceKind;
use zorki_core::mcp::Format;

use super::super::{
    configuration::{ConfigRoot, Configuration},
    locations::{SkillGroup, SkillScope},
};

pub(in crate::discovery) const CONFIG: Configuration = Configuration {
    id: "claude-code",
    format: Format::ClaudeCodeJson,
    filename: ".claude.json",
    label: "~/.claude.json",
    root: ConfigRoot::Home,
    extension: None,
};

pub(in crate::discovery) const SKILLS: &[SkillGroup] = &[SkillGroup {
    scope: SkillScope::UserAndProject,
    kind: SourceKind::ClaudeCode,
    path: ".claude/skills",
    nested: &[],
}];
