use std::borrow::Cow;
use std::collections::BTreeSet;

use crate::base::{InputIssue, Scope, SourceId};
use crate::coverage::InspectionKind;
use crate::inventory::lock::candidate_keys;

use super::super::{
    Area, Change, Gap, LocationState, Observation, Presence, Projection, Reason, SkillState,
};

pub(in crate::environment) struct SourceComparison<'a> {
    first_checked: BTreeSet<&'a SourceId>,
    expanded_names: BTreeSet<&'a str>,
    project_candidates: BTreeSet<String>,
    project_sources_checked: bool,
}

impl<'a> SourceComparison<'a> {
    pub(super) fn between(
        before: &'a Projection,
        now: &'a Observation,
        gaps: &mut Cow<'a, [Gap]>,
    ) -> Self {
        let project_unavailable = gaps.iter().any(|gap| matches!(gap.area, Area::Project));
        let mut sources = Self {
            first_checked: BTreeSet::new(),
            expanded_names: BTreeSet::new(),
            project_candidates: BTreeSet::new(),
            project_sources_checked: !project_unavailable,
        };
        let mut current = now.projection.locations.iter().peekable();
        for old in &before.locations {
            while let Some(first) = current.next_if(|location| location.source < old.source) {
                sources.record_expansion(first, gaps);
            }
            if current
                .next_if(|location| location.source == old.source)
                .is_some()
            {
                continue;
            }
            if old.source.scope == Scope::Project {
                sources.project_sources_checked = false;
                if project_unavailable {
                    continue;
                }
            }
            gaps.to_mut().push(Gap::new(
                Area::Skills(old.source.clone(), None),
                InspectionKind::SkillDiscovery,
                Reason::Input(InputIssue::NotChecked),
            ));
        }
        for first in current {
            sources.record_expansion(first, gaps);
        }
        if !sources.first_checked.is_empty() {
            for skill in &now.projection.skills {
                if sources.first_checked(&skill.id.source) {
                    let folder = now
                        .folder_labels
                        .get(&skill.id)
                        .map_or_else(|| skill.folder(), String::as_str);
                    let name = skill.declared_name.as_deref().unwrap_or(folder);
                    sources.expanded_names.insert(name);
                    if skill.id.source.scope == Scope::Project {
                        sources
                            .project_candidates
                            .extend(candidate_keys(name, folder));
                    }
                }
            }
        }
        sources
    }

    fn record_expansion(&mut self, location: &'a LocationState, gaps: &mut Cow<'a, [Gap]>) {
        // A failed check already has a current discovery exception and cannot supply a Skill.
        if matches!(location.presence, Presence::Present | Presence::Absent) {
            self.first_checked.insert(&location.source);
            gaps.to_mut().push(Gap::new(
                Area::Skills(location.source.clone(), None),
                InspectionKind::SkillDiscovery,
                Reason::BaselineSourceNotChecked,
            ));
        }
    }

    pub(in crate::environment) fn first_checked(&self, source: &SourceId) -> bool {
        self.first_checked.contains(source)
    }

    pub(in crate::environment) fn addition(&self, source: &SourceId) -> Change {
        if self.first_checked(source) {
            Change::Unknown
        } else {
            Change::Added
        }
    }

    pub(super) fn group_expanded(&self, name: &str) -> bool {
        self.expanded_names.contains(name)
    }

    pub(in crate::environment) fn origin_covered(
        &self,
        old: Option<&SkillState>,
        now: &SkillState,
    ) -> bool {
        now.id.source.scope != Scope::Project
            || (self.project_sources_checked
                && (self.first_checked(&now.id.source)
                    || !old
                        .and_then(|skill| skill.origin.as_ref())
                        .into_iter()
                        .chain(now.origin.as_ref())
                        .any(|origin| self.project_candidates.contains(&origin.entry))))
    }
}
