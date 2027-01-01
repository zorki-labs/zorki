use zorki_core::environment::{BaselineSession, Observation};
use zorki_core::inventory::{InputIssue, Resources, Skill, SkillId};

use super::review::{ManifestReview, collect_review};
use crate::discovery::{packages::baseline::capture_scripts, plan::baseline::BaselinePlan};

impl ManifestReview for BaselineSession {
    fn inspect_skill(
        &mut self,
        id: SkillId,
        folder: String,
        input: Result<&[u8], InputIssue>,
        resources: Resources,
    ) -> Skill {
        BaselineSession::inspect_skill(self, id, folder, input, resources)
    }

    fn body_reviewed(&self, skill: &Skill) -> bool {
        BaselineSession::body_reviewed(self, skill)
    }
}

pub(crate) fn environment(plan: &BaselinePlan, mut session: BaselineSession) -> Observation {
    debug_assert_eq!(plan.profile(), session.profile());
    let capture_packages = session.includes_packages();
    let mut inputs = collect_review(plan.discovery(), &mut session, capture_packages);
    if let Some(mut capture) = session.packages()
        && let Some(files) = inputs.collect_packages(|_, skill, directory, budget| {
            capture_scripts(directory, skill, budget, &capture)
        })
    {
        for (skill, files) in files {
            capture.record(skill, files);
        }
    }
    session.finish(inputs.inventory, inputs.links)
}
