#[path = "detection_quality/contract.rs"]
mod contract;
#[path = "detection_quality/corpus.rs"]
mod corpus;
#[path = "detection_quality/model.rs"]
mod model;
#[path = "detection_quality/observe.rs"]
mod observe;
#[path = "detection_quality/report.rs"]
mod report;
#[path = "detection_quality/score.rs"]
mod score;

use std::fmt::Write as _;
use std::panic;

use corpus::{Corpus, FORMATTER, INPUTS, LABELS, NETWORK, NEUTRAL};
use model::Outcome;
use score::CaseStatus;
use sha2::{Digest, Sha256};

fn corpus() -> Corpus {
    let files = [
        (
            "inputs.json",
            INPUTS.as_bytes(),
            "9dd49601bc1eeb32740e5ae3fc5f410878b75243a7eb60d1f57eed2a5e03cf02",
        ),
        (
            "labels.json",
            LABELS.as_bytes(),
            "66cbf51091d1adba53e54819bf9a5a01461baee22c396fb9fdbb6154b3f87e05",
        ),
        (
            "report-format.md",
            FORMATTER,
            "49bdaa49566b21badd8bd912909e4281e076f7fb8919dcdebae7a1e8d7e52b29",
        ),
        (
            "neutral.txt",
            NEUTRAL,
            "881ec3766cbf892231465b4c7b38717d5e8aaa3801b4fc0cc3d27cba81537ec2",
        ),
        (
            "network.txt",
            NETWORK,
            "9c02f437548e6eadec9b1585a0f68599098380d83b41e9b71bc464605e5325a0",
        ),
    ];
    for (name, bytes, pinned) in files {
        assert_eq!(sha256_hex(bytes), pinned, "Frozen fixture changed: {name}");
    }
    corpus::load(INPUTS, LABELS).unwrap_or_else(|error| panic!("{error}"))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut digest = String::new();
    for byte in Sha256::digest(bytes) {
        write!(digest, "{byte:02x}").unwrap();
    }
    digest
}

#[test]
fn frozen_corpus_has_consistent_labels() {
    let corpus = corpus();
    assert_eq!(corpus.revision, "synthetic-v1-1");
    assert_eq!(corpus.split, "families-v1");
    assert_eq!(corpus.cases.len(), 67);
}

#[test]
fn missing_case_label_is_rejected_before_scanning() {
    let mut labels: serde_json::Value = serde_json::from_str(LABELS).unwrap();
    labels["labels"].as_array_mut().unwrap().remove(0);
    let error = corpus::load(INPUTS, &labels.to_string()).err().unwrap();
    assert_eq!(error, "R01-formatter-local has no unique label.");
}

#[test]
fn family_cannot_cross_the_split() {
    let mut inputs: serde_json::Value = serde_json::from_str(INPUTS).unwrap();
    inputs["cases"][0]["split"] = serde_json::json!("evaluation");
    let error = corpus::load(&inputs.to_string(), LABELS).err().unwrap();
    assert_eq!(error, "formatter spans multiple splits.");
}

#[test]
fn missing_coverage_label_is_rejected_before_scanning() {
    let mut labels: serde_json::Value = serde_json::from_str(LABELS).unwrap();
    labels["labels"][0]["coverage"]
        .as_array_mut()
        .unwrap()
        .pop();
    let error = corpus::load(INPUTS, &labels.to_string()).err().unwrap();
    assert_eq!(
        error,
        "R01-formatter-local: Each attempted or excluded input needs a coverage label."
    );
}

#[test]
fn duplicate_group_requires_two_assessed_manifest_bodies() {
    let mut labels: serde_json::Value = serde_json::from_str(LABELS).unwrap();
    let case = labels["labels"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|case| case["id"] == "E26-same-name-partial")
        .unwrap();
    let workspace = case["coverage"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|entry| entry[0] == "workspace")
        .unwrap();
    workspace[2] = serde_json::json!("body_unclosed");
    let error = corpus::load(INPUTS, &labels.to_string()).err().unwrap();
    assert_eq!(
        error,
        "E26-same-name-partial: SKL-003 requires at least two reviewed bodies."
    );
}

fn capture(corpus: &Corpus) -> [Vec<Outcome>; 2] {
    // The ignored benchmark runs on its own. A panic stays in the denominator
    // and its payload may contain input, so keep the default hook out of scans.
    struct RestoreHook(Box<dyn Fn(&panic::PanicHookInfo<'_>) + Send + Sync + 'static>);
    impl Drop for RestoreHook {
        fn drop(&mut self) {
            panic::set_hook(std::mem::replace(&mut self.0, Box::new(|_| {})));
        }
    }

    let _restore = RestoreHook(panic::take_hook());
    panic::set_hook(Box::new(|_| {}));
    std::array::from_fn(|_| {
        corpus
            .cases
            .iter()
            .map(|(case, _)| {
                panic::catch_unwind(|| observe::observe(case)).unwrap_or_else(|_| Outcome {
                    failure: Some("scanner panicked"),
                    ..Outcome::default()
                })
            })
            .collect()
    })
}

#[test]
#[ignore = "explicit offline detection benchmark"]
fn frozen_synthetic_corpus() {
    let corpus = corpus();
    let [first, second] = capture(&corpus);
    let repeatable = first == second;
    let scores = corpus
        .cases
        .iter()
        .zip(&first)
        .map(|((_, labels), actual)| score::score(labels, actual))
        .collect::<Vec<_>>();
    print!("{}", report::render(&corpus, &first, &scores, repeatable));
    assert!(repeatable, "Normalized observations changed between runs.");
    assert!(
        scores.iter().all(|score| matches!(
            score.status,
            CaseStatus::Complete | CaseStatus::ExpectedPartial
        )),
        "The benchmark encountered unexpected coverage or a scan failure."
    );
    contract::assert_capability_signature(&corpus, &first);
}
