mod coverage;
mod evidence;

use std::io::{self, Write};

use serde::Serialize;
use zorki_core::inventory::ArtifactIdRef;
use zorki_core::skill_package::{ANALYZER, CapabilitySources, UNAVAILABLE_SCRIPT_LABEL};
use zorki_core::skill_review::Inspection;

const MANIFEST: &str = "SKILL.md";

pub(crate) fn render_inspect(out: &mut impl Write, inspection: &Inspection) -> io::Result<()> {
    serde_json::to_writer(&mut *out, &Report::from(inspection)).map_err(io::Error::from)?;
    out.write_all(b"\n")
}

#[derive(Serialize)]
struct Report<'a> {
    schema_version: u32,
    kind: &'static str,
    producer: Producer,
    scope: &'static str,
    coverage: coverage::Coverage<'a>,
    summary: Summary,
    findings: evidence::Findings<'a>,
    capabilities: evidence::Capabilities<'a>,
}

impl<'a> From<&'a Inspection> for Report<'a> {
    fn from(inspection: &'a Inspection) -> Self {
        let review = inspection.review();
        let package = inspection.package();
        let summary = inspection.summary();
        Self {
            schema_version: 1,
            kind: "zorki.inspect",
            producer: Producer {
                version: env!("CARGO_PKG_VERSION"),
                ruleset: review.ruleset(),
                script_analyzer: ANALYZER,
            },
            scope: "selected_package",
            coverage: coverage::Coverage::from(inspection),
            summary: Summary {
                bodies_reviewed: review.bodies_reviewed(),
                scripts_inspected: summary.inspected,
                scripts_incomplete: summary.incomplete,
                scripts_skipped: summary.skipped,
                unsupported_entries: summary.unsupported,
                unanalyzed_code: summary.unanalyzed,
                nested_directories: summary.nested,
                code_outside_scripts: summary.outside,
                absent_directories: summary.absent,
                empty_directories: summary.empty,
                unavailable_inputs: summary.unavailable,
                findings: review.findings().len(),
                observed_capabilities: package
                    .matched_capabilities()
                    .filter(CapabilitySources::is_observed)
                    .count(),
            },
            findings: evidence::Findings(review.findings()),
            capabilities: evidence::Capabilities(package),
        }
    }
}

#[derive(Serialize)]
struct Producer {
    version: &'static str,
    ruleset: &'static str,
    script_analyzer: &'static str,
}

#[derive(Serialize)]
struct Summary {
    bodies_reviewed: usize,
    scripts_inspected: usize,
    scripts_incomplete: usize,
    scripts_skipped: usize,
    unsupported_entries: usize,
    unanalyzed_code: usize,
    nested_directories: usize,
    code_outside_scripts: usize,
    absent_directories: usize,
    empty_directories: usize,
    unavailable_inputs: usize,
    findings: usize,
    observed_capabilities: usize,
}

#[derive(Debug, Serialize)]
struct SafePath<'a> {
    path: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    path_withheld: Option<bool>,
}

impl<'a> SafePath<'a> {
    fn script(artifact: Option<ArtifactIdRef<'a>>) -> Self {
        Self::new(
            artifact
                .map(ArtifactIdRef::relative_path)
                .filter(|path| *path != UNAVAILABLE_SCRIPT_LABEL),
        )
    }

    fn new(path: Option<&'a str>) -> Self {
        let path = path.filter(|path| {
            !path
                .chars()
                .any(|ch| ch.is_control() || crate::evidence::is_bidi_control(ch))
        });
        Self {
            path,
            path_withheld: path.is_none().then_some(true),
        }
    }
}

#[cfg(test)]
mod tests;
