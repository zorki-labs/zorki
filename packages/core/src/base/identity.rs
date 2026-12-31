use serde::{Deserialize, Serialize};

use super::RelativePath;

/// Where a skill location was checked.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
pub enum Scope {
    /// User-level configuration.
    User,
    /// The selected project root.
    Project,
}

/// Known kinds of skill directories. These are storage locations only.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
pub enum SourceKind {
    /// Shared .agents directory.
    Shared,
    /// Claude Code directory.
    ClaudeCode,
    /// Cursor directory.
    Cursor,
    /// Additional Codex home directory.
    CodexHome,
    /// Codex home's known .system directory.
    CodexSystem,
    /// The root of an explicitly selected package.
    #[serde(skip)]
    Package,
}

/// Stable identity of an input group within a discovery selection.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SourceId {
    /// Discovery scope. A selected package uses its own location kind.
    pub scope: Scope,
    /// Directory convention.
    pub kind: SourceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    anchor: Option<RelativePath>,
}

impl SourceId {
    /// Transient identity for one explicitly selected package.
    pub const SELECTED_PACKAGE: Self = Self::fixed(Scope::Project, SourceKind::Package);

    /// The fixed location defined by a source adapter.
    pub const fn fixed(scope: Scope, kind: SourceKind) -> Self {
        Self {
            scope,
            kind,
            anchor: None,
        }
    }

    /// An instance identified by a relative path under the adapter's selected root.
    pub const fn anchored(scope: Scope, kind: SourceKind, anchor: RelativePath) -> Self {
        Self {
            scope,
            kind,
            anchor: Some(anchor),
        }
    }

    /// Relative group root, when the adapter selects several instances of one kind.
    pub fn anchor(&self) -> Option<&RelativePath> {
        self.anchor.as_ref()
    }
}

/// Stable identity of an observed Skill. Display names can repeat.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SkillId {
    /// Directory identity.
    pub source: SourceId,
    /// Relative manifest path with slash separators.
    pub relative_path: RelativePath,
}

impl SkillId {
    /// Identity of a manifest submitted directly for package inspection.
    pub fn selected_package() -> Self {
        Self {
            source: SourceId::SELECTED_PACKAGE,
            relative_path: RelativePath("SKILL.md".into()),
        }
    }

    /// Parent of the manifest relative to its source, when the manifest is nested.
    pub fn directory(&self) -> Option<&str> {
        self.relative_path.strip_suffix("/SKILL.md")
    }
}
