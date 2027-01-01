use std::collections::BTreeSet;

use crate::base::{InputIssue, Language, MAX_INPUT_BYTES};
use crate::coverage::Problem;
use crate::evidence::Capability;
use crate::rules::{RULESET, rule_catalog};

use super::plan::{CapabilityMode, ManifestPlan, ScriptPlan};
use super::registry::{
    AnalyzerId, AnalyzerInput, AnalyzerLimit, EvidenceRequirement, SCRIPT_EVIDENCE_VERSION,
    analyzer, analyzer_catalog,
};
use super::report::AnalyzerOutput;

#[test]
fn registered_analyzers_have_stable_ids_and_cover_the_rule_catalog() {
    let analyzers: Vec<_> = analyzer_catalog().collect();
    let ids: Vec<_> = analyzers
        .iter()
        .map(|analyzer| analyzer.id.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "manifest-instructions",
            "manifest-capabilities",
            "manifest-comparison",
            "python",
            "shell"
        ],
    );
    let mut produced_rule_sources = BTreeSet::new();
    for analyzer in analyzers {
        assert_eq!(
            super::registry::analyzer(analyzer.id.as_str()),
            Some(analyzer)
        );
        assert!(!analyzer.version.is_empty());
        assert!(!analyzer.requirements.is_empty());
        assert!(!analyzer.limits.is_empty());
        assert!(!analyzer.outputs.is_empty());
        for output in analyzer.outputs {
            if let AnalyzerOutput::Findings(source) = output {
                for rule in rule_catalog().filter(|rule| rule.sources.contains(source)) {
                    assert!(
                        produced_rule_sources.insert((rule.id, *source)),
                        "repeated producer for {} from {source:?}",
                        rule.id,
                    );
                }
            }
        }
    }
    let expected_rule_sources = rule_catalog()
        .flat_map(|rule| rule.sources.iter().map(move |&source| (rule.id, source)))
        .collect();
    assert_eq!(produced_rule_sources, expected_rule_sources);
    assert!(analyzer("unknown-analyzer").is_none());
}

#[test]
fn requesting_manifest_capabilities_keeps_the_same_rules_and_comparison() {
    use AnalyzerId::{ManifestCapabilities, ManifestComparison, ManifestInstructions};

    let ids = |mode| {
        ManifestPlan::new(mode)
            .analyzers()
            .map(|analyzer| analyzer.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(CapabilityMode::Skip),
        [ManifestInstructions, ManifestComparison]
    );
    assert_eq!(
        ids(CapabilityMode::Analyze),
        [
            ManifestInstructions,
            ManifestCapabilities,
            ManifestComparison
        ],
    );
    for id in [ManifestInstructions, ManifestComparison] {
        assert_eq!(analyzer(id.as_str()).unwrap().version, RULESET);
    }
    let capabilities = analyzer(ManifestCapabilities.as_str()).unwrap();
    assert_eq!(capabilities.version, "manifest-cap-v1");
    assert_eq!(capabilities.input, AnalyzerInput::SkillManifest);
    assert_eq!(
        capabilities.requirements,
        [EvidenceRequirement::ManifestBody]
    );
    assert!(
        capabilities
            .outputs
            .contains(&AnalyzerOutput::ExampleCapabilities(&[
                Capability::NetworkAccess,
                Capability::ProgramExecution,
                Capability::DependencyInstallation,
            ]))
    );
}

#[test]
fn script_plans_resolve_existing_bounded_analyzers_by_language() {
    for (language, id, bytes) in [
        (
            Language::Python,
            AnalyzerId::Python,
            b"from urllib.request import urlopen\nurlopen('https://example.invalid/synthetic')\n"
                .as_slice(),
        ),
        (
            Language::Shell,
            AnalyzerId::Shell,
            b"curl example.invalid/synthetic\n".as_slice(),
        ),
    ] {
        let descriptor = ScriptPlan::new(language).analyzer();
        assert_eq!(descriptor.id, id);
        assert_eq!(descriptor.version, SCRIPT_EVIDENCE_VERSION);
        assert_eq!(descriptor.input, AnalyzerInput::Script(language));
        assert_eq!(descriptor.requirements, [EvidenceRequirement::ScriptText]);
        assert!(
            descriptor
                .limits
                .contains(&AnalyzerLimit::FileBytes(MAX_INPUT_BYTES))
        );
        let review = ScriptPlan::new(language).inspect(bytes).unwrap();
        assert_eq!(review.language, language);
        assert!(
            review
                .evidence
                .iter()
                .any(|evidence| evidence.capability == Capability::NetworkAccess)
        );
    }
    assert_eq!(
        ScriptPlan::new(Language::Python).inspect(&vec![b' '; MAX_INPUT_BYTES + 1]),
        Err(Problem::Input(InputIssue::FileLimit)),
    );
}
