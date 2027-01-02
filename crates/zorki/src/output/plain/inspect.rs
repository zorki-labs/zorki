use crate::output::plain::Text;
use std::io::{self, Write};

use zorki_core::coverage::{BodyCoverage, Coverage};
use zorki_core::evidence::Evidence;
use zorki_core::evidence::Lines;
use zorki_core::inventory::MetadataIssue;
use zorki_core::skill_package::{ANALYZER, OutsideCode, OutsideKind, PackageFiles, ScriptOutcome};
use zorki_core::skill_review::Inspection;

use super::inventory::{plural, safe_text, wrapped};
use super::layout::Tone;
use super::package_review::{
    capability_check, reference, render_action_counts, render_capability_header,
    render_coverage_counts, render_script, render_sources,
};

pub(crate) fn render_skill_demo(out: &mut Text<'_>, inspection: &Inspection) -> io::Result<()> {
    out.heading(format_args!("Zorki · Built-in Skill demo"))?;
    render_summary(out, inspection)?;
    if out.quiet() {
        return render_coverage_counts(out, inspection.summary());
    }
    out.line(
        "  ",
        &format!(
            "{} promises to format a report locally.",
            safe_text(inspection.name())
        ),
    )?;
    render_findings(out, inspection, false)?;
    render_capabilities(out, inspection)?;
    writeln!(out)?;
    out.tinted(
        Tone::Metadata,
        "  ",
        "Static inspection only. The sample script was never run.",
    )?;
    out.tinted(
        Tone::Metadata,
        "  ",
        "Intent and data transfer remain unknown. Skill safety is unverified.",
    )?;
    out.line("  ", "Try your own Skill with zorki inspect path/to/skill")
}

pub(crate) fn render_inspect(
    out: &mut Text<'_>,
    inspection: &Inspection,
    verbose: bool,
) -> io::Result<()> {
    let review = inspection.review();
    let summary = inspection.summary();
    out.heading(format_args!(
        "Zorki · Inspect · {}",
        safe_text(inspection.name())
    ))?;
    render_summary(out, inspection)?;
    if out.quiet() {
        let warnings = inspection.metadata().len() + review.gaps().len();
        if warnings > 0 {
            out.line("  ", &format!("{warnings} input warnings"))?;
        }
        return render_coverage_counts(out, summary);
    }
    if verbose {
        out.tinted(
            Tone::Metadata,
            "  ",
            &format!("Ruleset {} · Script analyzer {ANALYZER}", review.ruleset()),
        )?;
    }
    render_findings(out, inspection, verbose)?;
    render_capabilities(out, inspection)?;
    writeln!(out, "\n  Input coverage")?;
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
    writeln!(out)?;
    out.tinted(Tone::Metadata, "  ", "Scope: SKILL.md and direct Python and shell files under scripts/. Other possible code is listed by name.")?;
    out.tinted(
        Tone::Metadata,
        "  ",
        "Static observations for manual review. Execution and data transfer remain unknown.",
    )
}

fn render_summary(out: &mut Text<'_>, inspection: &Inspection) -> io::Result<()> {
    let report = inspection.review();
    let summary = inspection.summary();
    let detail =
        (report.coverage() == Coverage::Limited).then_some("Possible code was not analyzed");
    out.coverage(report.coverage(), detail)?;
    let bodies = report.bodies_reviewed();
    out.line(
        "  ",
        &format!(
            "1 instruction file selected · {bodies} {} reviewed · {} {} inspected",
            plural(bodies, "body", "bodies"),
            summary.inspected,
            plural(summary.inspected, "script", "scripts")
        ),
    )?;
    render_action_counts(out, report.findings().len(), Some(summary))
}

fn render_findings(out: &mut Text<'_>, inspection: &Inspection, verbose: bool) -> io::Result<()> {
    for finding in inspection.review().findings() {
        let rule = finding.rule();
        out.finding(
            rule.id.as_str(),
            format_args!("{}", rule.title),
            rule.priority,
        )?;
        out.tinted(
            Tone::Metadata,
            "    ",
            &format!(
                "{} priority · confidence {}",
                rule.priority, rule.confidence
            ),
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
        out.help(rule.id.as_str())?;
        if verbose {
            wrapped(out, "    ", &format!("Limit: {}", rule.limitation))?;
        }
    }
    Ok(())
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
        render_capability_header(out, &sources, None)?;
        render_sources(out, &sources)?;
        wrapped(out, "    ", capability_check(capability))?;
        out.help(capability.id())?;
    }
    Ok(())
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
