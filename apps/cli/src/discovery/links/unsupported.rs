use std::collections::BTreeMap;

use zorki_core::inventory::{Inventory, Skill, SkillLocation, SourceId};
use zorki_core::skill_review::ReviewedLink;

use super::super::plan::DiscoveryPlan;
use crate::local_fs::{Directory, ReadBudget};

pub(in crate::discovery) struct ReviewLinks;

impl ReviewLinks {
    pub(in crate::discovery) fn new(_plan: &DiscoveryPlan) -> Self {
        Self
    }

    pub(in crate::discovery) fn needs_parent(&self, _location: &SkillLocation) -> bool {
        false
    }

    pub(in crate::discovery) fn resolve(
        &self,
        _inventory: &Inventory,
        _body_reviewed: impl Fn(&Skill) -> bool,
        _parents: &BTreeMap<SourceId, Directory>,
        _budget: &mut ReadBudget,
    ) -> Vec<ReviewedLink> {
        Vec::new()
    }
}
