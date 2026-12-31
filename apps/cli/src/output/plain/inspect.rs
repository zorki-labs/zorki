use std::io::{self, Write};

use zorki_core::coverage::{BodyCoverage, Coverage};
use zorki_core::evidence::Evidence;
use zorki_core::evidence::Lines;
use zorki_core::inventory::MetadataIssue;
use zorki_core::skill_package::{ANALYZER, PackageFiles, ScriptOutcome};
use zorki_core::skill_review::Inspection;

use super::inventory::{plural, safe_text, wrapped};
use super::package_review::{
    capability_check, reference, render_coverage_counts, render_script, render_sources,
};
use super::review::capability_label;

pub(crate) fn render_inspect(
    out: &mut impl Write,
    inspection: &Inspection,
    verbose: bool,
) -> io::Result<()> {
    let review = inspection.review();
    let summary = inspection.summary();
    let bodies = review.bodies_reviewed();
    let scripts = summary.inspected;
    let findings = review.findings().len();
    let coverage = review.coverage();
    writeln!(out, "ZORKI | Inspect")?;
    wrapped(
        out,
        "  ",
        &format!(
            "{} · {bodies} {} reviewed · {scripts} {} inspected · {findings} security {}",
            safe_text(inspection.name()),
            plural(bodies, "body", "bodies"),
            plural(scripts, "script", "scripts"),
            plural(findings, "finding", "findings"),
        ),
    )?;
    writeln!(
        out,
        "  Ruleset {} · Script analyzer {ANALYZER}",
        review.ruleset()
    )?;

    for finding in review.findings() {
        let rule = finding.rule();
        writeln!(
            out,
            "\n  {}  {} · confidence {}",
            rule.id, rule.priority, rule.confidence,
        )?;
        if let Evidence::Instruction {
            line,
            additional_lines,
            ..
        } = &finding.evidence()
        {
            reference(
                out,
                "Instruction",
                "SKILL.md",
                Lines {
                    first: *line,
                    additional: *additional_lines,
                },
            )?;
        }
        wrapped(out, "    ", rule.basis)?;
        wrapped(out, "    ", rule.recommendation)?;
        if verbose {
            wrapped(out, "    ", &format!("Limit: {}", rule.limitation))?;
        }
    }

    let package = inspection.package();
    let sources = package.observed_capabilities();
    if sources.len() == 0 && coverage == Coverage::Complete {
        writeln!(
            out,
            "\n  No supported operations recognized in the checked inputs."
        )?;
    }
    for sources in sources {
        let capability = sources.capability;
        writeln!(
            out,
            "\n  {}  {}",
            capability.id(),
            capability_label(capability)
        )?;
        render_sources(out, &sources)?;
        wrapped(out, "    ", capability_check(capability))?;
    }

    let coverage = match coverage {
        Coverage::Complete => "Complete",
        Coverage::Partial => "Partial",
    };
    writeln!(out, "\n  Coverage: {coverage}")?;
    if review.body_coverage() == BodyCoverage::Reviewed {
        writeln!(out, "    SKILL.md · Body reviewed")?;
    } else {
        for gap in review.gaps() {
            wrapped(out, "    ", &format!("SKILL.md · {}", gap.reason))?;
        }
    }
    for issue in inspection.metadata() {
        let warning = match issue {
            MetadataIssue::MissingFrontmatter => "YAML frontmatter missing",
            MetadataIssue::InvalidFrontmatter => {
                "YAML frontmatter invalid or outside parser limits"
            }
            MetadataIssue::MissingName if verbose => "Declared name missing",
            MetadataIssue::InvalidName => "Declared name invalid",
            _ => continue,
        };
        wrapped(out, "    ", &format!("SKILL.md · {warning}"))?;
    }
    render_coverage_counts(out, summary)?;
    match package.files() {
        PackageFiles::Listed(scripts) => {
            for script in scripts {
                let completely_inspected = matches!(script.outcome, ScriptOutcome::Inspected(_))
                    && script.outcome.problem().is_none();
                if verbose || !completely_inspected {
                    render_script(out, "    ", script)?;
                }
            }
        }
        PackageFiles::Skipped(issue) => wrapped(out, "    ", &format!("scripts/ · {issue}"))?,
        _ => {}
    }
    if verbose {
        writeln!(out)?;
        wrapped(
            out,
            "  ",
            "Scope · SKILL.md and direct Python and shell files under scripts/. Other package contents are outside this inspection.",
        )?;
    }
    writeln!(out)?;
    wrapped(
        out,
        "  ",
        "Static observations for manual review. Execution and data transfer remain unknown.",
    )
}
