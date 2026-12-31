use zorki_core::coverage::{InspectionKind, InspectionOutcome, InspectionTarget};
use zorki_core::environment::{CapabilitySource, FindingTarget};
use zorki_core::evidence::Language;

use super::*;

const PROFILES: [BaselineProfile; 2] = [BaselineProfile::Environment, BaselineProfile::Packages];
const NETWORK: &[u8] =
    b"from urllib.request import urlopen\nurlopen('https://example.invalid/test')\n";
const NEUTRAL: &[u8] = b"print('summary')\n";

fn capture(
    groups: Vec<SkillLocation>,
    mut review: BaselineSession,
    script: impl Fn(&SkillId) -> Option<&'static [u8]>,
    lock: Option<&[u8]>,
) -> Observation {
    if let Some(mut packages) = review.packages() {
        for skill in groups.iter().flat_map(|group| &group.skills) {
            let files = if let Some(bytes) = script(skill.id()) {
                let artifact = ArtifactIdRef::script(skill.id(), "scripts/audit.py").unwrap();
                PackageFiles::Listed(vec![packages.inspect_script(
                    artifact,
                    Language::Python,
                    bytes,
                )])
            } else {
                PackageFiles::Absent
            };
            packages.record(skill.id().clone(), files);
        }
    }
    let scope = if lock.is_some() {
        ProjectScope::Selected
    } else {
        ProjectScope::UserOnly
    };
    let inventory = build_inventory(Vec::new(), scope, groups, lock.map(Ok));
    review.finish(inventory, Vec::new())
}

#[test]
fn newly_checked_source_differs_from_confirmed_baseline_absence() {
    for profile in PROFILES {
        let observe = |prior, now_has_skill| {
            let mut review = session(profile);
            let mut groups = vec![group(source(0), Vec::new())];
            if now_has_skill {
                let skill =
                    skill_with_manifest(&mut review, &source(1), NESTED_MANIFEST, SCRIPT_MANIFEST);
                groups.insert(0, group(source(1), vec![skill]));
            } else if let Some(status) = prior {
                groups.push(SkillLocation {
                    status,
                    ..group(source(1), Vec::new())
                });
            }
            capture(groups, review, |_| None, None)
        };
        let now = observe(None, true);
        for prior in [None, Some(Ok(())), Some(Err(InputIssue::Missing))] {
            let baseline = Baseline::new(baseline_key(), 0, observe(prior, false)).unwrap();
            let changes = baseline.compare(&now).unwrap();
            let expanded = prior.is_none();
            assert_eq!(changes.partial(), expanded, "{profile:?} {prior:?}");
            assert!(changes.current_complete());
            assert_eq!(changes.count(Change::Added), usize::from(!expanded));
            assert_eq!(changes.count(Change::Unknown), usize::from(expanded));
            assert_eq!(changes.new_findings().len(), usize::from(!expanded));
            assert_eq!(changes.gaps().len(), usize::from(expanded));
            if let Some(packages) = changes.packages() {
                let expected = if expanded {
                    Change::Unknown
                } else {
                    Change::Added
                };
                assert_eq!(packages.skills()[0].body, Some(expected));
                assert_eq!(packages.skills()[0].capabilities[0].change, expected);
            }
        }
    }
}

#[test]
fn empty_scope_expansion_is_reported_once_and_has_no_object_deltas() {
    for profile in PROFILES {
        let baseline = Baseline::new(
            baseline_key(),
            0,
            capture(
                vec![group(source(1), Vec::new())],
                session(profile),
                |_| None,
                None,
            ),
        )
        .unwrap();
        for status in [Ok(()), Err(InputIssue::Missing)] {
            let mut newly_checked = group(source(0), Vec::new());
            newly_checked.status = status;
            let now = capture(
                vec![group(source(1), Vec::new()), newly_checked],
                session(profile),
                |_| None,
                None,
            );
            let changes = baseline.compare(&now).unwrap();
            assert!(changes.partial());
            assert!(changes.current_complete());
            assert!(changes.skills().is_empty());
            assert!(
                changes
                    .packages()
                    .is_none_or(|packages| packages.skills().is_empty())
            );
            let [record] = changes
                .inspection_exceptions()
                .collect::<Vec<_>>()
                .try_into()
                .unwrap();
            assert_eq!(record.operation, InspectionKind::SkillDiscovery);
            assert_eq!(record.target, InspectionTarget::Source(&source(0), None));
            assert_eq!(
                record.outcome,
                InspectionOutcome::Skipped(Reason::BaselineSourceNotChecked)
            );
        }
    }
}

#[test]
fn unobserved_current_source_does_not_confirm_script_or_skill_removal() {
    for profile in PROFILES {
        let mut review_before = session(profile);
        let known = skill(&mut review_before, &source(0), NESTED_MANIFEST);
        let baseline = Baseline::new(
            baseline_key(),
            0,
            capture(
                vec![group(source(0), vec![known])],
                review_before,
                |_| Some(NETWORK),
                None,
            ),
        )
        .unwrap();
        for status in [
            None,
            Some(Err(InputIssue::Unreadable)),
            Some(Err(InputIssue::Missing)),
        ] {
            let groups = status
                .into_iter()
                .map(|status| SkillLocation {
                    status,
                    ..group(source(0), Vec::new())
                })
                .collect();
            let now = capture(groups, session(profile), |_| None, None);
            let changes = baseline.compare(&now).unwrap();
            let absent = status == Some(Err(InputIssue::Missing));
            assert_eq!(changes.count(Change::Removed), usize::from(absent));
            assert_eq!(changes.count(Change::Unknown), usize::from(!absent));
            if !absent {
                assert_eq!(changes.gaps().len(), 1);
                let reason = changes.gaps()[0].reason();
                assert_ne!(reason, Reason::BaselineSourceNotChecked);
                assert!(changes.partial());
            }
            if let Some(packages) = &changes.packages() {
                assert!(changes.partial());
                let package = &packages.skills()[0];
                assert_eq!(package.scripts[0].content, Some(Change::Unknown));
                assert_eq!(package.capabilities[0].change, Change::Unknown);
            }
        }
    }
}

fn named(
    builder: &mut BaselineSession,
    source: &SourceId,
    folder: &str,
    name: &str,
    body: &str,
) -> Skill {
    let manifest = format!("---\nname: {name}\ndescription: Check a sample.\n---\n{body}\n");
    builder.inspect_skill(
        SkillId {
            source: source.clone(),
            relative_path: format!("{folder}/SKILL.md").parse().unwrap(),
        },
        folder.into(),
        Ok(manifest.as_bytes()),
        Resources {
            scripts: Ok(0),
            references: Ok(false),
            assets: Ok(false),
        },
    )
}

#[test]
fn scope_expansion_keeps_independent_changes_and_current_package_lines() {
    let synth = |profile, after| {
        let mut review = session(profile);
        let common = source(1);
        let existing = vec![
            skill_with_manifest(
                &mut review,
                &common,
                NESTED_MANIFEST,
                if after { NETWORK_MANIFEST } else { MANIFEST },
            ),
            named(
                &mut review,
                &common,
                "copy",
                "review",
                "Read the $EXAMPLE_TOKEN.",
            ),
            named(
                &mut review,
                &common,
                "steady",
                "steady",
                "Check the formatting.",
            ),
            named(
                &mut review,
                &common,
                "steady-copy",
                "steady",
                if after {
                    "Check the formatting."
                } else {
                    "Check spacing."
                },
            ),
        ];
        let mut groups = vec![group(common.clone(), existing)];
        if after {
            let added = named(
                &mut review,
                &source(0),
                "review",
                "review",
                "Run the script audit.py.\n\n```sh\ncurl https://example.invalid/sample\n```",
            );
            groups.push(group(source(0), vec![added]));
        }
        capture(
            groups,
            review,
            |id| {
                if id.source != common || id.relative_path.as_str() == NESTED_MANIFEST {
                    Some(if after { NETWORK } else { NEUTRAL })
                } else {
                    None
                }
            },
            None,
        )
    };
    for profile in PROFILES {
        let baseline = Baseline::new(baseline_key(), 0, synth(profile, false)).unwrap();
        let now = synth(profile, true);
        let changes = baseline.compare(&now).unwrap();
        assert!(changes.partial());
        assert!(changes.current_complete());
        assert_eq!(changes.count(Change::Modified), 2);
        assert_eq!(changes.count(Change::Unknown), 1);
        assert_eq!(changes.count(Change::Added), 0);
        assert_eq!(changes.gaps().len(), 1);
        let [added] = changes.new_findings() else {
            panic!("expected an independent instruction");
        };
        assert_eq!(added.finding.rule, "SKL-002");
        assert_eq!(added.line, Some(5));
        let [removed] = changes.no_longer_observed() else {
            panic!("expected the independent conflict to resolve");
        };
        assert!(
            matches!(&removed.finding.target, FindingTarget::SameName { name, .. } if name == "steady")
        );
        if let Some(packages) = changes.packages() {
            let unknown = &packages.skills()[0];
            assert_eq!(unknown.change, Change::Unknown);
            assert_eq!(unknown.body, Some(Change::Unknown));
            let [script] = unknown.scripts.as_slice() else {
                panic!("expected a current script");
            };
            assert_eq!(script.content, Some(Change::Unknown));
            assert_eq!(script.capabilities[0].change, Change::Unknown);
            assert_eq!(script.evidence[0].lines.first, 2);
            assert!(
                unknown
                    .capabilities
                    .iter()
                    .all(|cap| cap.change == Change::Unknown)
            );
            for source in [
                CapabilitySource::Code,
                CapabilitySource::Instruction,
                CapabilitySource::Example,
            ] {
                assert!(unknown.capabilities.iter().any(|cap| cap.source == source));
            }
            let edited = packages
                .skills()
                .iter()
                .find(|skill| skill.skill().unwrap().id.relative_path.as_str() == NESTED_MANIFEST)
                .unwrap();
            assert_eq!(edited.scripts[0].content, Some(Change::Modified));
            assert_eq!(edited.scripts[0].capabilities[0].change, Change::Added);
        }
    }
}

#[test]
fn expanded_project_alias_withholds_only_the_affected_origin_change() {
    let synth = |profile, after| {
        let mut review = session(profile);
        let common = SourceId::fixed(Scope::Project, SourceKind::Shared);
        let new = SourceId::anchored(
            Scope::Project,
            SourceKind::Shared,
            "extra/skills".parse().unwrap(),
        );
        let mut groups = vec![group(
            common.clone(),
            vec![
                named(
                    &mut review,
                    &common,
                    "review",
                    "review",
                    if after {
                        "Check formatting."
                    } else {
                        "Check spacing."
                    },
                ),
                named(&mut review, &common, "other", "other", "Check tabs."),
            ],
        )];
        let before_lock = br#"{"version":2,"skills":{"review":{"source":"demo/review","sourceType":"github"},"other":{"source":"demo/old","sourceType":"github"}}}"#;
        let after_lock =
            br#"{"version":2,"skills":{"other":{"source":"demo/new","sourceType":"github"}}}"#;
        if after {
            groups.push(group(
                new.clone(),
                vec![named(
                    &mut review,
                    &new,
                    "review",
                    "separate",
                    "Check syntax.",
                )],
            ));
        }
        capture(
            groups,
            review,
            |_| None,
            Some(if after { after_lock } else { before_lock }),
        )
    };
    for profile in PROFILES {
        let baseline = Baseline::new(baseline_key(), 0, synth(profile, false)).unwrap();
        let now = synth(profile, true);
        let changes = baseline.compare(&now).unwrap();
        let [other, review, extra] = changes.skills() else {
            panic!("expected separate Skill deltas");
        };
        assert_eq!(other.fields, [SkillField::Origin]);
        assert_eq!(review.fields, [SkillField::Body]);
        assert_eq!(extra.change, Change::Unknown);
        if let Some(packages) = changes.packages() {
            assert_eq!(packages.skills()[0].fields, [SkillField::Origin]);
            assert_eq!(packages.skills()[1].fields, [SkillField::Body]);
        }
    }
}
