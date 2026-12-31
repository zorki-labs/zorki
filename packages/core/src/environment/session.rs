use crate::base::{InputIssue, Salt, SkillId};
use crate::inventory::{Inventory, Resources, Skill};
use crate::skill_review::{CapabilityMode, ReviewBuilder, ReviewedLink};

use super::package::PackageEvidence;
use super::{BaselineProfile, Observation, PackageCapture};

/// Collect manifest and package evidence for one baseline profile.
///
/// The application supplies bounded reads and keeps control of discovery.
/// A session derives all persistent fingerprints with the same salt.
pub struct BaselineSession {
    salt: Salt,
    review: ReviewBuilder,
    packages: Option<PackageEvidence>,
}

impl BaselineSession {
    /// Begin a fresh capture. Use the saved baseline's session for comparison.
    pub fn new(profile: BaselineProfile, salt: Salt) -> Self {
        let package_profile = profile == BaselineProfile::Packages;
        Self {
            salt,
            review: ReviewBuilder::for_baseline(
                if package_profile {
                    CapabilityMode::Analyze
                } else {
                    CapabilityMode::Skip
                },
                salt,
            ),
            packages: package_profile.then(PackageEvidence::default),
        }
    }

    /// Inspect metadata and body evidence from one bounded manifest read.
    pub fn inspect_skill(
        &mut self,
        id: SkillId,
        folder: String,
        input: Result<&[u8], InputIssue>,
        resources: Resources,
    ) -> Skill {
        self.review.inspect_skill(id, folder, input, resources)
    }

    /// Whether this session reviewed the supplied Skill's manifest body.
    pub fn body_reviewed(&self, skill: &Skill) -> bool {
        self.review.body_reviewed(skill)
    }

    /// The baseline profile selected for this session.
    pub const fn profile(&self) -> BaselineProfile {
        if self.includes_packages() {
            BaselineProfile::Packages
        } else {
            BaselineProfile::Environment
        }
    }

    /// Whether this session's profile includes script and manifest capability evidence.
    pub const fn includes_packages(&self) -> bool {
        self.packages.is_some()
    }

    /// Access the package collector when the selected profile includes scripts.
    pub fn packages(&mut self) -> Option<PackageCapture<'_>> {
        Some(self.packages.as_mut()?.capture(self.salt))
    }

    /// Project the inventory and collected evidence, including coverage gaps.
    pub fn finish(self, inventory: Inventory, reviewed_links: Vec<ReviewedLink>) -> Observation {
        Observation::project(
            inventory,
            self.review,
            reviewed_links,
            self.packages,
            self.salt,
        )
    }
}
