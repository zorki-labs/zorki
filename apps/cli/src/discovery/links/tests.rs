use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use zorki_core::coverage::SkipReason;
use zorki_core::inventory::{
    InputIssue, Inventory, Notice, ProjectScope, Resources, Scope, SkillId, SkillLocation,
    SourceId, SourceKind, build_inventory,
};
use zorki_core::skill_package::{PackageFiles, ScriptOutcome};
use zorki_core::skill_review::ReviewBuilder;

use super::{unix, unsupported};
use crate::discovery::{
    packages::ScriptScanner,
    plan::{DiscoveryPlan, RequestedEvidence},
};
use crate::local_fs::{Directory, ReadBudget};

const TARGET: &str = "../../.agents/skills/sample";
const MANIFEST: &[u8] =
    b"---\nname: sample\ndescription: Check a report.\n---\nReview the report.\n";
const SCRIPT: &[u8] = b"curl https://example.invalid\n";

struct Fixture(PathBuf);

impl Fixture {
    fn new(case: &str, names: &[&str]) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("zorki-links-{}-{case}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let fixture = Self(root);
        fs::create_dir_all(fixture.0.join(".agents/skills/sample/scripts")).unwrap();
        fs::write(fixture.0.join(".agents/skills/sample/SKILL.md"), MANIFEST).unwrap();
        fs::write(
            fixture.0.join(".agents/skills/sample/scripts/fetch.sh"),
            SCRIPT,
        )
        .unwrap();
        let link_dir = fixture.0.join(".claude/skills");
        fs::create_dir_all(&link_dir).unwrap();
        for name in names {
            symlink(TARGET, link_dir.join(name)).unwrap();
        }
        fixture
    }

    fn plan(&self) -> DiscoveryPlan {
        DiscoveryPlan::build(
            Some(self.0.clone()),
            None,
            true,
            RequestedEvidence::Review,
            |_| None,
        )
    }

    fn open(&self, relative: &str) -> Directory {
        Directory::open(&self.0.join(relative)).unwrap()
    }

    fn inventory(&self, review: &mut ReviewBuilder, names: &[&str], ambiguous: bool) -> Inventory {
        let source = SourceId::fixed(Scope::User, SourceKind::ClaudeCode);
        let mut links = location(source);
        links.notices.extend(names.iter().map(|name| Notice {
            relative_path: Some((*name).into()),
            issue: InputIssue::Link,
            affects_skill_identity: true,
        }));
        let bytes = self
            .open(".agents/skills/sample")
            .read(
                OsStr::new("SKILL.md"),
                &mut ReadBudget::new(0, MANIFEST.len()),
            )
            .unwrap();
        let mut sources = vec![links];
        let fixed = SourceId::fixed(Scope::User, SourceKind::Shared);
        let alias = SourceId::anchored(
            Scope::User,
            SourceKind::Shared,
            ".agents/skills".parse().unwrap(),
        );
        for source in std::iter::once(fixed).chain(ambiguous.then_some(alias)) {
            let skill = review.inspect_skill(
                SkillId {
                    source: source.clone(),
                    relative_path: "sample/SKILL.md".parse().unwrap(),
                },
                "sample".into(),
                Ok(&bytes),
                Resources {
                    scripts: Err(InputIssue::NotChecked),
                    references: Err(InputIssue::NotChecked),
                    assets: Err(InputIssue::NotChecked),
                },
            );
            let mut observed = location(source);
            observed.skills.push(skill);
            sources.push(observed);
        }
        build_inventory(Vec::new(), ProjectScope::UserOnly, sources, None)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn location(source: SourceId) -> SkillLocation {
    SkillLocation {
        source,
        label: "Synthetic source".into(),
        status: Ok(()),
        skills: Vec::new(),
        notices: Vec::new(),
    }
}

#[test]
fn unix_charges_link_text_in_order_and_keeps_reviewed_bodies_when_budget_runs_out() {
    let names = ["first", "second"];
    let fixture = Fixture::new("budget", &names);
    let mut review = ReviewBuilder::default();
    let inventory = fixture.inventory(&mut review, &names, false);
    let parents = BTreeMap::from([(
        SourceId::fixed(Scope::User, SourceKind::ClaudeCode),
        fixture.open(".claude/skills"),
    )]);
    // The first link fits. The second can return only a truncated byte.
    let mut budget = ReadBudget::new(0, TARGET.len() + 1);
    let matches = unix::ReviewLinks::new(&fixture.plan()).resolve(
        &inventory,
        |skill| review.body_reviewed(skill),
        &parents,
        &mut budget,
    );
    assert!(!budget.has_bytes());
    let report = review.finish(&inventory, matches, None);
    assert_eq!(report.bodies_reviewed(), 1);
    let [matched] = report.reviewed_links() else {
        panic!("expected exactly one confirmed link");
    };
    assert_eq!(matched.relative_path, "first");
    let [gap] = report.gaps() else {
        panic!("expected exactly one coverage gap");
    };
    assert_eq!(gap.relative_path(), Some("second"));
    assert_eq!(gap.reason, SkipReason::Input(InputIssue::Link));
}

#[test]
fn unix_keeps_link_unverified_when_two_observed_sources_claim_the_same_directory() {
    let names = ["link"];
    let fixture = Fixture::new("ambiguous", &names);
    let mut review = ReviewBuilder::default();
    let inventory = fixture.inventory(&mut review, &names, true);
    let parents = BTreeMap::from([(
        SourceId::fixed(Scope::User, SourceKind::ClaudeCode),
        fixture.open(".claude/skills"),
    )]);
    let matches = unix::ReviewLinks::new(&fixture.plan()).resolve(
        &inventory,
        |skill| review.body_reviewed(skill),
        &parents,
        &mut ReadBudget::new(0, TARGET.len() + 1),
    );
    let report = review.finish(&inventory, matches, None);
    assert_eq!(report.bodies_reviewed(), 2);
    assert!(report.reviewed_links().is_empty());
    let [gap] = report.gaps() else {
        panic!("expected exactly one coverage gap");
    };
    assert_eq!(gap.relative_path(), Some("link"));
    assert_eq!(gap.reason, SkipReason::Input(InputIssue::Link));
}

#[test]
fn unsupported_links_stay_unverified_and_leave_the_next_package_its_budget() {
    let names = ["link"];
    let fixture = Fixture::new("unsupported", &names);
    let mut review = ReviewBuilder::default();
    let inventory = fixture.inventory(&mut review, &names, false);
    let source = SourceId::fixed(Scope::User, SourceKind::ClaudeCode);
    let parents = BTreeMap::from([(source.clone(), fixture.open(".claude/skills"))]);
    let resolver = unsupported::ReviewLinks::new(&fixture.plan());
    assert!(!resolver.needs_parent(inventory.inputs().source(&source).unwrap()));

    let mut budget = ReadBudget::new(1, SCRIPT.len());
    let matches = resolver.resolve(
        &inventory,
        |_| panic!("the fallback cannot confirm a body"),
        &parents,
        &mut budget,
    );
    let report = review.finish(&inventory, matches, None);
    assert!(report.reviewed_links().is_empty());
    let [gap] = report.gaps() else {
        panic!("expected exactly one coverage gap");
    };
    assert_eq!(gap.source(), Some(&source));
    assert_eq!(gap.relative_path(), Some("link"));
    assert_eq!(gap.reason, SkipReason::Input(InputIssue::Link));

    let package = fixture.open(".agents/skills/sample");
    let PackageFiles::Listed(scripts) = ScriptScanner::default().inspect(&package, &mut budget)
    else {
        panic!("expected the package directory to fit in the remaining budget");
    };
    assert!(
        matches!(scripts.as_slice(), [script] if matches!(script.outcome, ScriptOutcome::Inspected(_)))
    );
}
