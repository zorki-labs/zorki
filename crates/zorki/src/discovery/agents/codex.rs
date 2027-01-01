use zorki_core::inventory::SourceKind;
use zorki_core::mcp::Format;

use super::super::{
    configuration::{ConfigRoot, Configuration},
    locations::{RootOverride, SkillDirectory, SkillGroup, SkillScope},
};

pub(crate) const ROOT: RootOverride = RootOverride {
    variable: "CODEX_HOME",
    default_directory: ".codex",
};

pub(in crate::discovery) const CONFIG: Configuration = Configuration {
    id: "codex",
    format: Format::CodexToml,
    filename: "config.toml",
    label: "~/.codex/config.toml",
    root: ConfigRoot::Override(ROOT, "$CODEX_HOME/config.toml"),
    extension: Some("toml"),
};

pub(in crate::discovery) const SKILLS: &[SkillGroup] = &[SkillGroup {
    scope: SkillScope::UserOverride(ROOT),
    kind: SourceKind::CodexHome,
    path: "skills",
    nested: &[SkillDirectory {
        kind: SourceKind::CodexSystem,
        name: ".system",
    }],
}];
