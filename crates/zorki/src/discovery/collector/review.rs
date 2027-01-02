use std::collections::BTreeMap;

use zorki_core::inventory::{
    InputIssue, Inventory, Resources, Skill, SkillId, SkillLocation, SourceId,
};
use zorki_core::skill_package::PackageFiles;
use zorki_core::skill_review::{ReviewBuilder, ReviewReport, ReviewedLink};

use super::super::links::ReviewLinks;
use super::super::packages::{PackageInputs, ScriptScanner};
use super::super::plan::ReviewPlan;
use super::{Collection, DiscoveryPlan, collect_inventory};
use crate::local_fs::{Directory, ReadBudget};

pub(super) trait ManifestReview {
    fn inspect_skill(
        &mut self,
        id: SkillId,
        folder: String,
        input: Result<&[u8], InputIssue>,
        resources: Resources,
    ) -> Skill;

    fn body_reviewed(&self, skill: &Skill) -> bool;
}

impl ManifestReview for ReviewBuilder {
    fn inspect_skill(
        &mut self,
        id: SkillId,
        folder: String,
        input: Result<&[u8], InputIssue>,
        resources: Resources,
    ) -> Skill {
        ReviewBuilder::inspect_skill(self, id, folder, input, resources)
    }

    fn body_reviewed(&self, skill: &Skill) -> bool {
        ReviewBuilder::body_reviewed(self, skill)
    }
}

pub(super) struct ReviewCapture<'a> {
    pub(super) manifests: &'a mut dyn ManifestReview,
    pub(super) parents: BTreeMap<SourceId, Directory>,
    pub(super) packages: Option<PackageInputs>,
    links: ReviewLinks,
}

impl ReviewCapture<'_> {
    pub(super) fn needs_parent(&self, location: &SkillLocation) -> bool {
        self.packages.is_some() || self.links.needs_parent(location)
    }
}

pub(super) struct ReviewedInputs {
    pub(super) inventory: Inventory,
    pub(super) links: Vec<ReviewedLink>,
    packages: Option<PackageInputs>,
    parents: BTreeMap<SourceId, Directory>,
    budget: ReadBudget,
}

impl ReviewedInputs {
    pub(super) fn collect_packages<Entry>(
        &mut self,
        inspect: impl FnMut(
            &mut ScriptScanner,
            &SkillId,
            &Directory,
            &mut ReadBudget,
        ) -> PackageFiles<Entry>,
    ) -> Option<BTreeMap<SkillId, PackageFiles<Entry>>> {
        Some(self.packages.take()?.collect(
            &self.inventory,
            &self.parents,
            &mut self.budget,
            inspect,
        ))
    }
}

pub(super) fn collect_review(
    plan: &DiscoveryPlan,
    manifests: &mut dyn ManifestReview,
    packages: bool,
) -> ReviewedInputs {
    let mut capture = ReviewCapture {
        manifests,
        parents: BTreeMap::new(),
        packages: packages.then(PackageInputs::default),
        links: ReviewLinks::new(plan),
    };
    let mut collection = Collection {
        review: Some(&mut capture),
        budget: plan.budget(),
    };
    let inventory = collect_inventory(plan, &mut collection);
    let mut budget = collection.budget;
    let links = capture.links.resolve(
        &inventory,
        |skill| capture.manifests.body_reviewed(skill),
        &capture.parents,
        &mut budget,
    );
    ReviewedInputs {
        inventory,
        links,
        packages: capture.packages,
        parents: capture.parents,
        budget,
    }
}

pub(crate) fn review(
    plan: &ReviewPlan,
    scripts_started: impl FnOnce(usize),
) -> (Inventory, ReviewReport) {
    let mut review = ReviewBuilder::default();
    let mut inputs = collect_review(&plan.discovery, &mut review, plan.packages);
    if plan.packages {
        scripts_started(inputs.inventory.skill_count());
    }
    let files =
        inputs.collect_packages(|scanner, _, directory, budget| scanner.inspect(directory, budget));
    let report = review.finish(&inputs.inventory, inputs.links, files);
    (inputs.inventory, report)
}
