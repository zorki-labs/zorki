use std::path::{Path, PathBuf};

use zorki_core::environment::BaselineProfile;

use super::{DiscoveryPlan, RequestedEvidence};
use crate::discovery::registry::baseline::SkillLocationLabels;

/// A discovery selection for one persistent baseline profile.
pub(crate) struct BaselinePlan {
    discovery: DiscoveryPlan,
    profile: BaselineProfile,
}

impl BaselinePlan {
    pub(crate) fn for_cli(
        project: Option<PathBuf>,
        user_only: bool,
        profile: BaselineProfile,
    ) -> Self {
        Self {
            discovery: DiscoveryPlan::for_cli(project, user_only, RequestedEvidence::Baseline),
            profile,
        }
    }

    pub(crate) fn discovery(&self) -> &DiscoveryPlan {
        &self.discovery
    }

    pub(crate) fn profile(&self) -> BaselineProfile {
        self.profile
    }
}

impl DiscoveryPlan {
    pub(crate) fn home_path(&self) -> Option<&Path> {
        self.home.as_deref()
    }

    pub(crate) fn project_path(&self) -> Option<&Path> {
        self.project.as_ref()?.path.as_deref().ok()
    }

    pub(crate) fn skill_labels(&self) -> SkillLocationLabels<'_> {
        SkillLocationLabels(&self.overrides)
    }
}
