use zorki_core::inventory::SourceId;

use super::skill_location;
use crate::discovery::locations::Overrides;

#[derive(Clone, Copy)]
pub(crate) struct SkillLocationLabels<'a>(pub(in crate::discovery) &'a Overrides);

impl SkillLocationLabels<'_> {
    pub(crate) fn path(self, source: &SourceId) -> Option<String> {
        let (group, child) = skill_location(source.kind)?;
        let customized = group
            .scope
            .override_root()
            .is_some_and(|root| self.0.get(root).is_some());
        if let Some(anchor) = source.anchor() {
            return Some(group.label_at(source.scope, customized, anchor.as_str()));
        }
        let label = group.label(source.scope, customized);
        Some(match child {
            Some(child) => format!("{label}/{child}"),
            None => label,
        })
    }
}
