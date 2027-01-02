use crate::output::plain::Text;
use std::io::{self, Write};

use zorki_core::coverage::{BodyCoverage, Coverage};
use zorki_core::evidence::Evidence;
use zorki_core::evidence::Lines;
use zorki_core::inventory::MetadataIssue;
use zorki_core::skill_package::{ANALYZER, OutsideCode, OutsideKind, PackageFiles, ScriptOutcome};
use zorki_core::skill_review::Inspection;

use super::inventory::{plural, safe_text, wrapped};
use super::package_review::{
    LIMITED, capability_check, reference, render_coverage_counts, render_script, render_sources,
};
use super::review::capability_label;

pub(crate) fn render_skill_demo(out: &mut Text<'_>, inspection: &Inspection) -> io::Result<()> {
    let review = inspection.review();
    let findings = review.findings().len();
    out.heading(format_args!("ZORKI | Built-in Skill demo"))?;
    if out.quiet() {
        return quiet(out, inspection);
    }
    wrapped(
        out,
        "  ",
        &format!(
            "{} promises to format a report locally.",
            safe_text(inspection.name())
        ),
    )?;
    render_capabilities(out, inspection)?;
    writeln!(out, "\n  Coverage: {}", coverage_label(review.coverage()))?;
    writeln!(
        out,
        "  {findings} security {}",
        plural(findings, "finding", "findings")
    )?;
    writeln!(
        out,
        "\n  Static inspection only. The sample script was never run."
    )?;
    writeln!(
        out,
        "  Intent and data transfer remain unknown. Skill safety is unverified."
    )?;
    writeln!(out, "  Try your own Skill with zorki inspect path/to/skill")
}

pub(crate) fn render_inspect(
    out: &mut Text<'_>,
    inspection: &Inspection,
    verbose: bool,
) -> io::Result<()> {
    let review = inspection.review();
    let summary = inspection.summary();
    let bodies = review.bodies_reviewed();
    let scripts = summary.inspected;
    let findings = review.findings().len();
    out.heading(format_args!("ZORKI | Inspect"))?;
    if out.quiet() {
        return quiet(out, inspection);
    }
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

    render_capabilities(out, inspection)?;
    writeln!(out, "\n  Coverage: {}", coverage_label(review.coverage()))?;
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
    let package = inspection.package();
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
    if let Some(outside) = package.outside() {
        render_outside(out, outside, verbose)?;
    }
    if verbose {
        writeln!(out)?;
        wrapped(
            out,
            "  ",
            "Scope · SKILL.md and direct Python and shell files under scripts/. Elsewhere in the package, only names of possible code are listed.",
        )?;
    }
    writeln!(out)?;
    wrapped(
        out,
        "  ",
        "Static observations for manual review. Execution and data transfer remain unknown.",
    )
}

fn quiet(out: &mut Text<'_>, inspection: &Inspection) -> io::Result<()> {
    let report = inspection.review();
    let summary = inspection.summary();
    out.line(
        "  ",
        &format!("Coverage: {}", coverage_label(report.coverage())),
    )?;
    out.line(
        "  ",
        &format!(
            "{} bodies reviewed · {} scripts inspected",
            report.bodies_reviewed(),
            summary.inspected
        ),
    )?;
    out.line(
        "  ",
        &format!(
            "{} security findings · {} code capabilities to review · {} ambiguous candidates",
            report.findings().len(),
            summary.observed_pairs(),
            summary.ambiguous_pairs()
        ),
    )?;
    render_coverage_counts(out, summary)
}

fn render_capabilities(out: &mut Text<'_>, inspection: &Inspection) -> io::Result<()> {
    let sources = inspection.package().matched_capabilities();
    if sources.len() == 0 && inspection.review().coverage() == Coverage::Complete {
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
    Ok(())
}

fn coverage_label(coverage: Coverage) -> &'static str {
    match coverage {
        Coverage::Complete => "Complete",
        Coverage::Limited => LIMITED,
        Coverage::Partial => "Partial",
    }
}

/// Names shown before a default report refers to `--verbose`.
const OUTSIDE_PREVIEW: usize = 20;

fn render_outside(out: &mut Text<'_>, outside: &OutsideCode, verbose: bool) -> io::Result<()> {
    let entries = outside.entries();
    if !entries.is_empty() {
        writeln!(out, "\n  Possible code outside inspection scope")?;
        let shown = if verbose {
            entries.len()
        } else {
            entries.len().min(OUTSIDE_PREVIEW)
        };
        for entry in &entries[..shown] {
            let path = safe_text(entry.relative_path());
            let line = match entry.kind() {
                OutsideKind::File => path,
                OutsideKind::Link => format!("{path} · Link not followed"),
                OutsideKind::Directory => format!("{path}/ · Directory not listed"),
            };
            wrapped(out, "    ", &line)?;
        }
        let hidden = entries.len() - shown;
        if hidden != 0 {
            writeln!(out, "    {hidden} more. Use --verbose to list them.")?;
        }
        let count = entries.len();
        let noun = if entries
            .iter()
            .all(|entry| entry.kind() == OutsideKind::File)
        {
            plural(count, "file", "files")
        } else {
            plural(count, "entry", "entries")
        };
        writeln!(out, "\n  {count} {noun} identified by name only.")?;
        writeln!(out, "  File contents were not read.")?;
    }
    if let Some(issue) = outside.issue() {
        writeln!(out)?;
        wrapped(
            out,
            "  ",
            &format!("Files outside scripts/ were not fully listed · {issue}"),
        )?;
    }
    Ok(())
}
