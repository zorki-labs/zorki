use zorki_core::coverage::{BodyCoverage, Coverage, SkipReason};
use zorki_core::environment::{
    Baseline, BaselineError, BaselineProfile, BaselineSession, Salt, ScopeKey,
};
use zorki_core::inventory::{
    Inventory, LockStatus, Origin, ProjectScope, Resources, Scope, Skill, SkillId, SkillLocation,
    SourceId, SourceKind, build_inventory,
};
use zorki_core::skill_package::{OutsideCode, PackageFiles};
use zorki_core::skill_review::ReviewBuilder;

const MANIFEST: &[u8] =
    b"---\nname: example\ndescription: Check the sample.\n---\nRead the $EXAMPLE_TOKEN.\n";
const RESOURCES: Resources = Resources {
    scripts: Ok(0),
    references: Ok(false),
    assets: Ok(false),
};
const SALT: [u8; 32] = [32; 32];

fn skill_id() -> SkillId {
    SkillId {
        source: SourceId::fixed(Scope::Project, SourceKind::Shared),
        relative_path: "example/SKILL.md".parse().unwrap(),
    }
}

fn inventory(skill: Skill) -> Inventory {
    build_inventory(
        Vec::new(),
        ProjectScope::Selected,
        vec![SkillLocation {
            source: skill.id().source.clone(),
            label: ".agents/skills".into(),
            status: Ok(()),
            skills: vec![skill],
            notices: Vec::new(),
        }],
        Some(Ok(br#"{"version":2,"skills":{"example":{"source":"demo/example","sourceType":"github"}}}"#)),
    )
}

#[test]
fn review_reads_checked_inventory_and_its_findings() {
    let mut review = ReviewBuilder::default();
    let skill = review.inspect_skill(skill_id(), "example".into(), Ok(MANIFEST), RESOURCES);
    assert_eq!(skill.id(), &skill_id());
    assert_eq!(skill.name(), "example");
    assert_eq!(skill.folder(), "example");
    assert_eq!(skill.description(), Some("Check the sample."));
    assert!(skill.metadata().is_empty());
    assert_eq!(skill.resources().scripts, Ok(0));
    let inventory = inventory(skill);
    assert_eq!(inventory.project(), &ProjectScope::Selected);
    assert!(inventory.assistants().is_empty());
    assert!(matches!(inventory.lock(), LockStatus::Read { .. }));
    let observed = inventory.inputs().skill(&skill_id()).unwrap();
    assert!(matches!(observed.origin(), Origin::LockFile(_)));
    let report = review.finish(&inventory, Vec::new(), None);
    let [finding] = report.findings() else {
        panic!("Expected one finding");
    };
    assert_eq!(report.coverage(), Coverage::Complete);
    assert_eq!(report.bodies_reviewed(), 1);
    assert_eq!(finding.name(), "example");
    assert_eq!(finding.rule_id().as_str(), "SKL-001");
}

#[test]
fn explicit_inspection_reads_the_selected_skill_result() {
    let mut review = ReviewBuilder::default();
    let skill = review.inspect_skill(
        SkillId::selected_package(),
        "Unnamed Skill".into(),
        Ok(MANIFEST),
        RESOURCES,
    );
    let inspection = review.finish_selected(skill, PackageFiles::Absent, OutsideCode::default());
    assert_eq!(inspection.name(), "example");
    assert!(inspection.metadata().is_empty());
    assert_eq!(inspection.package().skill(), &SkillId::selected_package());
    assert_eq!(inspection.review().coverage(), Coverage::Complete);
}

#[test]
fn baseline_session_finishes_inventory_and_keeps_foreign_reads_unverified() {
    let scope = ScopeKey::derive(&[b"synthetic-session"]);
    let salt = Salt::new(SALT);
    let mut session = BaselineSession::new(BaselineProfile::Environment, salt);
    let skill = session.inspect_skill(skill_id(), "example".into(), Ok(MANIFEST), RESOURCES);
    let baseline = Baseline::new(scope, 0, session.finish(inventory(skill), Vec::new())).unwrap();

    let mut comparison = baseline.session();
    let skill = comparison.inspect_skill(skill_id(), "example".into(), Ok(MANIFEST), RESOURCES);
    let current = comparison.finish(inventory(skill), Vec::new());
    let changes = baseline.compare(&current).unwrap();
    assert!(changes.current_complete());
    assert!(changes.skills().is_empty());

    let mut foreign = baseline.session();
    let skill = foreign.inspect_skill(skill_id(), "example".into(), Ok(MANIFEST), RESOURCES);
    let foreign_inventory = inventory(skill);
    let report = ReviewBuilder::default().finish(&foreign_inventory, Vec::new(), None);
    assert_eq!(report.body_coverage(), BodyCoverage::Unavailable);
    assert_eq!(report.gaps()[0].reason, SkipReason::NotReviewed);
    assert!(report.findings().is_empty());

    let current = baseline.session().finish(foreign_inventory, Vec::new());
    let changes = baseline.compare(&current).unwrap();
    assert!(!changes.current_complete());
    assert!(changes.partial());
    assert!(changes.no_longer_observed().is_empty());
    assert!(matches!(
        Baseline::new(scope, 0, current),
        Err(BaselineError::Partial)
    ));
}
