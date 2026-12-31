use std::collections::BTreeMap;
use std::fmt::Write as _;

use zorki_core::evidence::Capability;
use zorki_core::rules::RULESET;
use zorki_core::skill_package::ANALYZER;

use super::corpus::{Case, CaseLanguage, Corpus, Selection, Split};
use super::model::{Coverage, Key, Kind, Outcome, Target};
use super::score::{CaseStatus, Counts, Event, Match, Score, ratio};

type Row<'a> = (&'a Case, &'a Outcome, &'a Score<'a>);

fn percent(value: Option<f64>) -> String {
    value.map_or_else(|| "n/a".into(), |value| format!("{:.1}%", value * 100.0))
}

fn metrics_table(output: &mut String) {
    output.push_str(
        "| Domain | TP | FP | FN | Precision | Recall | F1 |\n\
         |---|---:|---:|---:|---:|---:|---:|\n",
    );
}

fn counts(rows: &[Row<'_>], include: impl Fn(&Event<'_>) -> bool) -> Counts {
    let mut counts = Counts::default();
    for (_, _, score) in rows {
        for event in score.events.iter().filter(|event| include(event)) {
            counts.add(event.matched);
        }
    }
    counts
}

fn write_counts(output: &mut String, label: &str, counts: Counts) {
    writeln!(
        output,
        "| {label} | {} | {} | {} | {} | {} | {} |",
        counts.tp,
        counts.fp,
        counts.fn_,
        percent(counts.precision()),
        percent(counts.recall()),
        percent(counts.f1())
    )
    .unwrap();
}

fn write_micro(output: &mut String, rows: &[Row<'_>], prefix: &str) {
    for track in ["SKL", "CAP"] {
        let pooled = counts(rows, |event| event.observation.key.id().starts_with(track));
        write_counts(output, &format!("{prefix}{track}"), pooled);
    }
}

fn write_macro(output: &mut String, rows: &[Row<'_>], label: &str, ids: &[&str]) {
    let defined = ids
        .iter()
        .filter_map(|id| counts(rows, |event| event.observation.key.id() == *id).f1())
        .collect::<Vec<_>>();
    let f1 = (!defined.is_empty()).then(|| defined.iter().sum::<f64>() / defined.len() as f64);
    writeln!(
        output,
        "| {label} | {}/{} | {} |",
        defined.len(),
        ids.len(),
        percent(f1)
    )
    .unwrap();
}

fn case_status(output: &mut String, label: &str, rows: &[Row<'_>]) {
    let mut counts = BTreeMap::<CaseStatus, usize>::new();
    let mut unexpected_partial = 0;
    for (_, actual, score) in rows {
        *counts.entry(score.status).or_default() += 1;
        if score.status == CaseStatus::UnexpectedCoverage
            && actual.coverage.iter().any(|entry| entry.2.gap())
        {
            unexpected_partial += 1;
        }
    }
    let count = |status| counts.get(&status).copied().unwrap_or_default();
    writeln!(
        output,
        "| {label} | {} | {} | {} | {unexpected_partial} | {} | {} |",
        rows.len(),
        count(CaseStatus::Complete),
        count(CaseStatus::ExpectedPartial),
        count(CaseStatus::UnexpectedCoverage) - unexpected_partial,
        count(CaseStatus::Failed),
    )
    .unwrap();
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Instruction => "Direct instruction",
        Kind::ShellExample => "Markdown shell example",
        Kind::Python => "Python code",
        Kind::Shell => "Shell code",
    }
}

fn subject(key: &Key) -> String {
    match key {
        Key::Finding { rule, target } => match target {
            Target::Skill(skill) => format!("{rule} / {skill}"),
            Target::Group(group) => format!("{rule} / [{}]", group.join(", ")),
        },
        Key::Capability {
            category,
            skill,
            kind,
            file,
        } => {
            format!("{category} / {skill} / {} / {file}", kind_name(*kind))
        }
    }
}

fn coverage_detail(entry: &Coverage) -> String {
    format!("{} / {} / {:?}", entry.0, entry.1, entry.2)
}

fn write_case_details(output: &mut String, rows: &[Row<'_>]) {
    for (case, actual, score) in rows {
        let mut details = Vec::new();
        if let Some(reason) = score.failure {
            details.push(format!("Failed scan: {reason}."));
        }
        if score.count_mismatch {
            let note = format!(
                "Unexpected Skill or reviewed body count: {} Skills and {} bodies.",
                actual.skills, actual.bodies
            );
            details.push(note);
        }
        for item in &score.coverage.expected_only {
            details.push(format!(
                "Expected coverage missing: {}.",
                coverage_detail(item)
            ));
        }
        for item in &score.coverage.actual_only {
            details.push(format!("Unexpected coverage: {}.", coverage_detail(item)));
        }
        if score.status == CaseStatus::ExpectedPartial {
            let gaps = actual
                .coverage
                .iter()
                .filter(|entry| entry.2.gap())
                .map(coverage_detail)
                .collect::<Vec<_>>();
            details.push(format!("Expected partial: {}.", gaps.join("; ")));
        }
        for event in &score.events {
            let subject = subject(&event.observation.key);
            match event.matched {
                Match::FalsePositive => details.push(format!("FP: {subject}.")),
                Match::FalseNegative => details.push(format!("FN: {subject}.")),
                Match::TruePositive => {
                    if let Some(([first, repeat], [observed, additional])) =
                        event.observation.at.zip(event.actual_at)
                    {
                        if first != observed {
                            details.push(format!(
                                "First line: {subject} / expected {first}, got {observed}."
                            ));
                        }
                        if repeat != additional {
                            details.push(format!(
                                "Repeats: {subject} / expected {repeat}, got {additional}."
                            ));
                        }
                    }
                }
            }
        }
        for observation in &score.unscored {
            details.push(format!(
                "Observation outside assessed input: {}.",
                subject(&observation.key)
            ));
        }
        for pair in &score.pairs.expected_only {
            details.push(format!(
                "Expected code/text pairing missing: {} / {} / {:?}.",
                pair.skill, pair.category, pair.text
            ));
        }
        for pair in &score.pairs.actual_only {
            details.push(format!(
                "Unexpected code/text pairing: {} / {} / {:?}.",
                pair.skill, pair.category, pair.text
            ));
        }
        if !details.is_empty() {
            let scope = match case.scope {
                Selection::UserAndProject => "user and project",
                Selection::UserOnly => "user only",
            };
            writeln!(output, "- `{}` ({scope}, {:?})", case.id, case.language).unwrap();
            for detail in details {
                writeln!(output, "  - {detail}").unwrap();
            }
        }
    }
}

pub fn render(
    corpus: &Corpus,
    actual: &[Outcome],
    scores: &[Score<'_>],
    repeatable: bool,
) -> String {
    let rows = corpus
        .cases
        .iter()
        .zip(actual)
        .zip(scores)
        .map(|(((case, _), actual), score)| (case, actual, score))
        .collect::<Vec<_>>();
    let regression = rows
        .iter()
        .copied()
        .filter(|(case, _, _)| case.split == Split::Regression)
        .collect::<Vec<_>>();
    let evaluation = rows
        .iter()
        .copied()
        .filter(|(case, _, _)| case.split == Split::Evaluation)
        .collect::<Vec<_>>();
    let pools = [
        ("All", rows.as_slice()),
        ("Regression", &regression),
        ("Evaluation", &evaluation),
    ];
    let skl = ["SKL-001", "SKL-002", "SKL-003", "SKL-004"];
    let cap = Capability::ALL.map(|kind| kind.id());
    let mut output = String::new();
    writeln!(
        output,
        "\n<<< BEGIN DETECTION QUALITY REPORT >>>\n\n## Typed benchmark results\n\nRuleset `{RULESET}`, script analyzer `{ANALYZER}`, corpus `{}`, split `{}`.\nTwo fresh scans produced {} normalized observations.\n",
        corpus.revision, corpus.split,
        if repeatable { "identical" } else { "different" }
    )
    .unwrap();

    output.push_str(
        "### Case coverage\n\n\
         | Split | Attempted | Complete | Expected partial | Unexpected partial | Other coverage mismatch | Failed |\n\
         |---|---:|---:|---:|---:|---:|---:|---:|\n",
    );
    for (label, pool) in pools {
        case_status(&mut output, label, pool);
    }
    output.push_str(
        "\nCoverage inputs counted by reason and scope class. A case may contain multiple inputs.\n\n\
         | Input state | Scope | Expected | Observed |\n|---|---|---:|---:|\n",
    );
    let mut totals = BTreeMap::<_, [usize; 2]>::new();
    for ((case, labels), outcome) in corpus.cases.iter().zip(actual) {
        for entry in &labels.coverage {
            totals
                .entry((entry.2, case.input_scope(&entry.0)))
                .or_default()[0] += 1;
        }
        for entry in &outcome.coverage {
            totals
                .entry((entry.2, case.input_scope(&entry.0)))
                .or_default()[1] += 1;
        }
    }
    for ((state, scope), [expected, observed]) in totals {
        use zorki_core::inventory::Scope;
        let scope = match scope {
            Some(Scope::User) => "User",
            Some(Scope::Project) => "Project",
            None => "Unknown",
        };
        writeln!(output, "| {state:?} | {scope} | {expected} | {observed} |").unwrap();
    }
    writeln!(
        output,
        "\nObservations outside the annotated assessment scope: {}.\n",
        scores
            .iter()
            .map(|score| score.unscored.len())
            .sum::<usize>()
    )
    .unwrap();

    output.push_str("### Findings and capabilities\n\n");
    metrics_table(&mut output);
    for (label, pool) in pools {
        write_micro(&mut output, pool, &format!("{label} / "));
    }
    for id in skl.iter().chain(&cap) {
        write_counts(
            &mut output,
            id,
            counts(&rows, |event| event.observation.key.id() == *id),
        );
    }
    output.push_str(
        "\nMacro-F1 averages individual rule or category F1 values with nonzero denominators.\n\n\
         | Domain | Defined / total | Macro-F1 |\n|---|---:|---:|\n",
    );
    for (label, pool) in pools {
        write_macro(&mut output, pool, &format!("{label} / SKL"), &skl);
        write_macro(&mut output, pool, &format!("{label} / CAP"), &cap);
    }
    output.push_str("\n### Language and evidence kinds\n\n");
    metrics_table(&mut output);
    for (language, label) in [(CaseLanguage::En, "EN"), (CaseLanguage::Ru, "RU")] {
        let pool = rows
            .iter()
            .copied()
            .filter(|(case, _, _)| case.language == language)
            .collect::<Vec<_>>();
        write_micro(&mut output, &pool, &format!("{label} / "));
    }
    for kind in Kind::ALL {
        let matches_kind = |event: &Event<'_>| matches!(&event.observation.key, Key::Capability { kind: actual, .. } if *actual == kind);
        write_counts(&mut output, kind_name(kind), counts(&rows, matches_kind));
        for id in cap {
            let counts = counts(&rows, |event| {
                matches_kind(event) && event.observation.key.id() == id
            });
            write_counts(&mut output, &format!("{id} / {}", kind_name(kind)), counts);
        }
    }

    let mut comparable = 0;
    let mut line_matches = 0;
    let mut repeat_matches = 0;
    for event in scores
        .iter()
        .flat_map(|score| &score.events)
        .filter(|event| event.matched == Match::TruePositive)
    {
        if let Some(([line, repeat], [actual_line, actual_repeat])) =
            event.observation.at.zip(event.actual_at)
        {
            comparable += 1;
            line_matches += usize::from(line == actual_line);
            repeat_matches += usize::from(repeat == actual_repeat);
        }
    }
    let neutral_assessed = scores
        .iter()
        .map(|score| score.neutral_assessed)
        .sum::<usize>();
    let neutral_flagged = scores
        .iter()
        .map(|score| score.neutral_flagged.len())
        .sum::<usize>();
    let neutral_excluded = scores
        .iter()
        .map(|score| score.neutral_excluded)
        .sum::<usize>();
    writeln!(
        output,
        "\n### Locations, neutral packages and code/text pairing\n\n\
         - First line matched for {line_matches}/{comparable} located true positives.\n\
         - Repeat count matched for {repeat_matches}/{comparable} located true positives.\n\
         - {neutral_flagged}/{neutral_assessed} fully assessed neutral packages had unexpected SKL findings ({}). {neutral_excluded} neutral annotations were excluded.\n\
         - Code/text pairs by Skill identity and capability category: {} exact, {} expected only, {} observed only.\n",
        percent(ratio(neutral_flagged, neutral_assessed)),
        scores.iter().map(|score| score.pairs.matched).sum::<usize>(),
        scores.iter().map(|score| score.pairs.expected_only.len()).sum::<usize>(),
        scores.iter().map(|score| score.pairs.actual_only.len()).sum::<usize>(),
    )
    .unwrap();
    output.push_str("### Divergent or partially assessed cases\n\n");
    write_case_details(&mut output, &rows);
    output.push_str("\n<<< END DETECTION QUALITY REPORT >>>\n");
    output
}
