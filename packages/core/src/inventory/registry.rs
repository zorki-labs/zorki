use super::{InputIssue, Skill, SkillId, SkillLocation, SourceId, SourceKind};

/// Deterministically ordered groups of input observations.
#[derive(Debug)]
pub struct InputRegistry {
    groups: Vec<SkillLocation>,
}

impl InputRegistry {
    /// Register Skill locations and their input coverage.
    ///
    /// A duplicate source, duplicate artifact, or mismatched membership leaves
    /// the affected group unavailable.
    pub fn from_locations(mut groups: Vec<SkillLocation>) -> Self {
        groups.sort_unstable_by(|left, right| left.source.cmp(&right.source));
        groups.dedup_by(|next, first| {
            let duplicate = next.source == first.source;
            if duplicate {
                discard_ambiguous(first);
                first.label = "Source".into();
            }
            duplicate
        });
        for group in &mut groups {
            group
                .skills
                .sort_unstable_by(|left, right| left.id.cmp(&right.id));
            if (group.status.is_err() && !group.skills.is_empty())
                || !group.skills.is_sorted_by(|left, right| left.id < right.id)
                || group.skills.iter().any(|skill| {
                    skill.id.source != group.source
                        || if group.source.kind == SourceKind::Package {
                            group.source != SourceId::SELECTED_PACKAGE
                                || skill.id.relative_path.as_str() != "SKILL.md"
                        } else {
                            skill.id.directory().is_none()
                        }
                })
            {
                discard_ambiguous(group);
            }
        }
        Self { groups }
    }

    /// Registered sources and their observed inputs in identity order.
    pub fn groups(&self) -> &[SkillLocation] {
        &self.groups
    }

    /// Look up the observed group and its coverage by identity.
    pub fn source(&self, id: &SourceId) -> Option<&SkillLocation> {
        let index = self
            .groups
            .binary_search_by(|group| group.source.cmp(id))
            .ok()?;
        Some(&self.groups[index])
    }

    /// Look up a Skill by its source and manifest path.
    pub fn skill(&self, id: &SkillId) -> Option<&Skill> {
        let group = self.source(&id.source)?;
        let index = group
            .skills
            .binary_search_by(|skill| skill.id.cmp(id))
            .ok()?;
        Some(&group.skills[index])
    }

    pub(super) fn groups_mut(&mut self) -> &mut [SkillLocation] {
        &mut self.groups
    }
}

fn discard_ambiguous(group: &mut SkillLocation) {
    group.status = Err(InputIssue::AmbiguousIdentity);
    group.skills.clear();
    group.notices.clear();
}
