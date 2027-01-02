use std::io::{self, Write};

use zorki_core::coverage::Coverage;
use zorki_core::inventory::{InputIssue, SourceId};
use zorki_core::skill_package::ANALYZER;

use crate::discovery::project::{McpCounts, McpIssue, ProjectReport};
use crate::evidence::terminal_key;

use super::inventory::{plural, wrapped};
use super::layout::Tone;
use super::package_review;
use super::review::{self, skill_path};
use super::{Text, render_warnings, transport_label};

pub(crate) fn render_project(
    out: &mut Text<'_>,
    report: &ProjectReport,
    mcp: &McpCounts,
    coverage: Coverage,
    verbose: bool,
) -> io::Result<()> {
    let review = &report.review;
    let inventory = &report.inventory;
    let packages = review.packages();
    let summary = packages.map(|packages| packages.summary());
    let scripts = summary.map_or(0, |summary| summary.inspected);

    out.heading(format_args!("Zorki · Project check"))?;
    let has_root_skill = inventory
        .inputs()
        .source(&SourceId::SELECTED_PACKAGE)
        .is_some_and(|location| !location.skills.is_empty());
    let scope = if has_root_skill {
        "Scope: selected directory only · includes root Skill"
    } else {
        "Scope: selected directory only"
    };
    out.tinted(Tone::Metadata, "  ", scope)?;
    out.coverage(
        coverage,
        (coverage == Coverage::Limited).then_some("Possible code was not analyzed"),
    )?;
    out.line(
        "  ",
        &format!(
            "{}/{} instruction {} reviewed · {scripts} {} inspected",
            review.bodies_reviewed(),
            review.skill_count(),
            plural(review.skill_count(), "file", "files"),
            plural(scripts, "script", "scripts")
        ),
    )?;
    package_review::render_action_counts(out, review.findings().len(), summary)?;
    out.line(
        "  ",
        &format!(
            "{} MCP {} · {} configuration {} read",
            mcp.declarations,
            plural(mcp.declarations, "declaration", "declarations"),
            mcp.checked,
            plural(mcp.checked, "file", "files")
        ),
    )?;
    if coverage == Coverage::Complete && review.skill_count() == 0 && mcp.checked == 0 {
        return render_empty(out);
    }

    if out.quiet() {
        let metadata = review::metadata_warning_count(inventory);
        out.line(
            "  ",
            &format!(
                "{} Skill input {} · {metadata} metadata {} · {} MCP {} unavailable · {} MCP {}",
                review.gaps().len(),
                plural(review.gaps().len(), "gap", "gaps"),
                plural(metadata, "warning", "warnings"),
                mcp.unavailable,
                plural(mcp.unavailable, "input", "inputs"),
                mcp.warnings,
                plural(mcp.warnings, "warning", "warnings")
            ),
        )?;
        if let Some(summary) = summary {
            package_review::render_coverage_counts(out, summary)?;
            if summary.outside > 0 || summary.outside_incomplete > 0 {
                out.line(
                    "  ",
                    &format!(
                        "{} possible code entries outside scripts/ · {} incomplete listings",
                        summary.outside, summary.outside_incomplete
                    ),
                )?;
            }
        }
        return Ok(());
    }

    if verbose {
        out.tinted(
            Tone::Metadata,
            "  ",
            &format!("Ruleset {} · Script analyzer {ANALYZER}", review.ruleset()),
        )?;
    }
    review::render_findings(out, inventory, review, verbose)?;
    if let Some(packages) = packages {
        package_review::render_observations(out, inventory, packages, verbose, true)?;
    }
    render_mcp(out, report, mcp, verbose)?;
    if verbose || coverage != Coverage::Complete || !review.gaps().is_empty() {
        review::render_coverage(out, inventory, review, verbose, false)?;
        if let Some(packages) = packages {
            package_review::render_coverage(out, inventory, packages, verbose)?;
            for package in packages.packages() {
                if let Some(listing) = package.outside()
                    && (!listing.entries().is_empty() || listing.issue().is_some())
                {
                    out.line("  ", &skill_path(inventory, package.skill()))?;
                    package_review::render_outside(out, listing, verbose)?;
                }
            }
        }
    }
    review::render_metadata_warnings(out, inventory, verbose)?;
    writeln!(out)?;
    out.tinted(
        Tone::Metadata,
        "  ",
        "Static observations only. Execution, effective access and data transfer remain unknown.",
    )
}

fn render_empty(out: &mut Text<'_>) -> io::Result<()> {
    writeln!(out, "\n  No supported project inputs found")?;
    out.line(
        "  ",
        "Skills: SKILL.md, .agents/skills/, .claude/skills/, .cursor/skills/",
    )?;
    out.line("  ", "MCP: .codex/config.toml, .cursor/mcp.json, .mcp.json")?;
    out.line("  ", "Try zorki demo to see a built-in Skill check.")
}

fn render_mcp(
    out: &mut Text<'_>,
    report: &ProjectReport,
    counts: &McpCounts,
    verbose: bool,
) -> io::Result<()> {
    if !verbose && counts.checked == 0 && counts.unavailable == 0 {
        return Ok(());
    }
    writeln!(out, "\n  Project MCP declarations")?;
    for input in &report.configurations {
        let label = format!("{} · {}", input.path, input.format.assistant());
        match &input.result {
            Ok(report) => {
                let snapshot = report.after();
                out.line("    ", &label)?;
                if snapshot.servers.is_empty() {
                    out.line("      ", "No servers in the supported section")?;
                }
                for (name, server) in &snapshot.servers {
                    wrapped(
                        out,
                        "      ",
                        &format!(
                            "{} · {}",
                            terminal_key(input.format, name),
                            transport_label(server.transport),
                        ),
                    )?;
                }
                render_warnings(out, snapshot)?;
            }
            Err(McpIssue::Input(InputIssue::Missing)) if !verbose => {}
            Err(issue) => out.line("    ", &format!("{label} · {issue}"))?,
        }
    }
    Ok(())
}
