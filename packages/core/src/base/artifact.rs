use super::SkillId;

/// Kind of a file associated with an observed Skill.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ArtifactKind {
    /// The Skill manifest.
    SkillManifest,
    /// A direct script entry.
    SkillScript,
}

/// Owned logical identity of a file in an observed Skill package.
///
/// Comparable within one discovery or snapshot scope. It carries no absolute
/// root, filesystem identity, file contents, or evidence coordinates.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ArtifactId {
    skill: SkillId,
    relative_path: Box<str>,
}

impl ArtifactId {
    /// Borrow the identity for comparison or rendering.
    pub fn as_borrowed(&self) -> ArtifactIdRef<'_> {
        ArtifactIdRef {
            skill: &self.skill,
            relative_path: &self.relative_path,
        }
    }
}

/// Borrowed logical identity of a file in an observed Skill package.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ArtifactIdRef<'a> {
    skill: &'a SkillId,
    relative_path: &'a str,
}

impl<'a> ArtifactIdRef<'a> {
    /// Identity of the package manifest.
    pub const fn manifest(skill: &'a SkillId) -> Self {
        Self {
            skill,
            relative_path: "SKILL.md",
        }
    }

    /// Identify a direct entry under `scripts/` from its package-relative label.
    ///
    /// Rejects missing or ambiguous labels. Output formats still apply their
    /// own rules for disclosing identifiers.
    pub fn script(skill: &'a SkillId, relative_path: &'a str) -> Option<Self> {
        let name = relative_path.strip_prefix("scripts/")?;
        if name.contains('/') || !super::path::is_relative(relative_path) {
            return None;
        }
        Some(Self {
            skill,
            relative_path,
        })
    }

    /// Source and manifest path that identify the owning Skill.
    pub const fn skill(self) -> &'a SkillId {
        self.skill
    }

    /// Slash-separated path within the package.
    pub const fn relative_path(self) -> &'a str {
        self.relative_path
    }

    /// Kind of the registered file.
    pub fn kind(self) -> ArtifactKind {
        if self.relative_path == "SKILL.md" {
            ArtifactKind::SkillManifest
        } else {
            ArtifactKind::SkillScript
        }
    }

    /// Copy the identity for storage beyond the lifetime of the report.
    pub fn into_owned(self) -> ArtifactId {
        ArtifactId {
            skill: self.skill.clone(),
            relative_path: self.relative_path.into(),
        }
    }
}
