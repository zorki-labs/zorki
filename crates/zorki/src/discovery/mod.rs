mod agents;
mod collector;
mod configuration;
mod links;
mod locations;
mod outside;
mod packages;
mod plan;
mod registry;
pub(crate) mod selected;
mod shared;

pub(crate) use collector::project;
pub(crate) use collector::{collect, review};
pub(crate) use plan::{DiscoveryPlan, RequestedEvidence, ReviewPlan};
pub(crate) use registry::{file_format, parse_format};
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) use {
    agents::codex::ROOT as CODEX_HOME_ROOT, collector::baseline::environment,
    plan::baseline::BaselinePlan, registry::baseline::SkillLocationLabels,
};

pub(crate) fn metadata_warning_count(inventory: &zorki_core::inventory::Inventory) -> usize {
    inventory
        .inputs()
        .groups()
        .iter()
        .flat_map(|group| &group.skills)
        .map(|skill| skill.metadata().len())
        .sum()
}
