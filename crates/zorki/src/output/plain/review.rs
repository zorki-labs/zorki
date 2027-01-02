use crate::discovery::metadata_warning_count;
use crate::output::plain::Text;
use std::collections::BTreeMap;
use std::io::{self, Write};

use zorki_core::coverage::{BodyCoverage, Coverage, SkipReason};
use zorki_core::evidence::{
    Capability, CapabilityEvidence, Comparison, ComparisonStatus, Evidence,
};
use zorki_core::inventory::{
    InputIssue, Inventory, MetadataIssue, ProjectScope, SkillId, SourceId,
};
use zorki_core::rules::RULE_COUNT;
use zorki_core::skill_package::ANALYZER;
use zorki_core::skill_review::ReviewReport;

use super::inventory::{origin_text, plural, render_lock_status, safe_text, scope_name, wrapped};
use super::{layout::Tone, package_review};

pub(crate) fn render_review(
    out: &mut Text<'_>,
    inventory: &Inventory,
    report: &ReviewReport,
    verbose: bool,
) -> io::Result<()> {
    let packages = report.packages();
    let summary = packages.map(|packages| packages.summary());
    let title = if packages.is_some() {
        "Skill package review"
    } else {
        "Skill instruction review"
    };
    let scope = match inventory.project() {
        ProjectScope::UserOnly => "User only",
        ProjectScope::SameAsHome => "User only (project is home)",
        ProjectScope::Unavailable(_) => "User + Project (unavailable)",
        ProjectScope::WorkingDirectory | ProjectScope::Selected => "User + Project",
        ProjectScope::NotChecked => "Selected package only",
    };
    out.heading(format_args!("Zorki · {title} · {scope}"))?;
    let skills = report.skill_count();
    let reviewed = report.bodies_reviewed();
    let findings = report.findings().len();
    let unverified = report.unverified_links();
    let coverage_detail = if unverified > 0 {
        Some(format!(
            "{unverified} unverified {}",
            plural(unverified, "link", "links")
        ))
    } else if report.coverage() == Coverage::Limited {
        Some("Possible code was not analyzed".into())
    } else {
        None
    };
    out.coverage(report.coverage(), coverage_detail.as_deref())?;
    if let Some(summary) = summary {
        out.line(
            "  ",
            &format!(
                "{reviewed}/{skills} instruction files reviewed · {} {} inspected",
                summary.inspected,
                plural(summary.inspected, "script", "scripts")
            ),
        )?;
    } else {
        out.line(
            "  ",
            &format!(
                "{skills} {} · {reviewed} {} reviewed",
                plural(skills, "skill", "skills"),
                plural(reviewed, "body", "bodies")
            ),
        )?;
    }
    package_review::render_action_counts(out, findings, summary)?;
    if out.quiet() {
        let metadata_warnings = metadata_warning_count(inventory);
        out.line(
            "  ",
            &format!(
                "{} skipped entries · {metadata_warnings} metadata warnings",
                report.gaps().len()
            ),
        )?;
        if let Some(summary) = summary {
            return package_review::render_coverage_counts(out, summary);
        }
        let count = report
            .capability_counts()
            .filter(|(_, counts)| counts.skills > 0)
            .count();
        return out.line(
            "  ",
            &format!("{count} instruction capability categories · companion scripts not analyzed"),
        );
    }
    if verbose {
        out.tinted(
            Tone::Metadata,
            "  ",
            &format!("Ruleset {} · {RULE_COUNT} rules", report.ruleset()),
        )?;
        if summary.is_some() {
            out.tinted(Tone::Metadata, "  ", &format!("Script analyzer {ANALYZER}"))?;
        }
    }

    render_findings(out, inventory, report, verbose)?;

    if let Some(packages) = packages {
        package_review::render_observations(out, inventory, packages, verbose, false)?;
    }
    render_capabilities(out, inventory, report, verbose)?;
    render_coverage(out, inventory, report, verbose, true)?;
    if let Some(packages) = packages {
        package_review::render_coverage(out, inventory, packages, verbose)?;
    }
    if skills == 0 && report.gaps().is_empty() {
        writeln!(out, "\n  No Skills found in the selected locations.")?;
    } else if reviewed == 0 {
        writeln!(out, "\n  No instruction bodies could be reviewed.")?;
    } else if findings == 0 && verbose {
        writeln!(out, "\n  No security rule matches in the reviewed bodies.")?;
    }

    let mut other_comparisons = report
        .comparisons()
        .iter()
        .filter(|comparison| comparison.status() != ComparisonStatus::Different)
        .peekable();
    if other_comparisons.peek().is_some() {
        writeln!(out, "\nSame-name instructions")?;
        for comparison in other_comparisons {
            let status = match comparison.status() {
                ComparisonStatus::Different => "different",
                ComparisonStatus::Matching => "matching",
                ComparisonStatus::Unknown => "unknown",
            };
            let copies = comparison.variants.iter().map(Vec::len).sum::<usize>();
            let unknown = comparison.unknown.len();
            wrapped(
                out,
                "  ",
                &format!(
                    "{} · {status} · {copies} reviewed · {unknown} unknown",
                    safe_text(&comparison.name),
                ),
            )?;
            if verbose || !comparison.unknown.is_empty() {
                render_copies(out, inventory, comparison, "    ")?;
            }
        }
    }

    render_metadata_warnings(out, inventory, verbose)?;

    if verbose {
        writeln!(out, "\nLocal origin")?;
        render_lock_status(out, inventory.lock())?;
        for source in inventory.inputs().groups() {
            for skill in &source.skills {
                wrapped(
                    out,
                    "  ",
                    &format!(
                        "{} · {}",
                        skill_path(inventory, skill.id()),
                        safe_text(&origin_text(skill.origin(), true))
                    ),
                )?;
            }
        }
        if skills > 0 {
            wrapped(
                out,
                "  ",
                "Lock-file evidence does not establish integrity or authorship.",
            )?;
        }
        writeln!(out)?;
        wrapped(
            out,
            "  ",
            "Text checks cover a limited set of English and Russian directives and shell examples.",
        )?;
        wrapped(
            out,
            "  ",
            if packages.is_some() {
                "Link matches compare paths only. Skill selection and script execution are unknown."
            } else {
                "Link matches compare paths only. Skill selection and companion contents are unknown."
            },
        )?;
    }
    writeln!(out)?;
    let scope = if packages.is_some() {
        "Scope: SKILL.md and direct scripts/ entries · plugin Skills excluded"
    } else {
        "Scope: SKILL.md · companion scripts not analyzed · plugin Skills excluded"
    };
    out.tinted(Tone::Metadata, "  ", scope)?;
    out.tinted(
        Tone::Metadata,
        "  ",
        "Static observations only. Execution, recipients and data transfer remain unknown.",
    )
}

pub(super) fn render_findings(
    out: &mut Text<'_>,
    inventory: &Inventory,
    report: &ReviewReport,
    verbose: bool,
) -> io::Result<()> {
    for finding in report.findings() {
        let rule = finding.rule();
        out.finding(
            rule.id.as_str(),
            format_args!("{} · {}", rule.title, safe_text(finding.name())),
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
        match &finding.evidence() {
            Evidence::Instruction {
                skill,
                line,
                additional_lines,
            } => {
                let path = skill_path(inventory, skill);
                wrapped(out, "    ", &format!("{path}:{line}"))?;
                if *additional_lines > 0 {
                    writeln!(
                        out,
                        "    +{additional_lines} additional matching {}",
                        plural(*additional_lines, "line", "lines")
                    )?;
                }
            }
            Evidence::Comparison(index) => {
                render_copies(out, inventory, &report.comparisons()[*index], "    ")?;
            }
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

pub(super) fn render_metadata_warnings(
    out: &mut Text<'_>,
    inventory: &Inventory,
    verbose: bool,
) -> io::Result<()> {
    for source in inventory.inputs().groups() {
        for skill in &source.skills {
            for issue in skill.metadata() {
                let reason = match issue {
                    MetadataIssue::MissingFrontmatter => "YAML frontmatter missing.",
                    MetadataIssue::InvalidFrontmatter => {
                        "YAML frontmatter invalid or outside parser limits."
                    }
                    MetadataIssue::MissingName if verbose => "Name missing.",
                    MetadataIssue::InvalidName if verbose => "Name invalid.",
                    MetadataIssue::NameMismatch if verbose => {
                        "Declared name differs from directory name."
                    }
                    _ => continue,
                };
                let fallback = if *issue == MetadataIssue::NameMismatch {
                    String::new()
                } else if skill.id().source == SourceId::SELECTED_PACKAGE {
                    format!(" Using {}.", safe_text(skill.name()))
                } else {
                    " Using directory name.".into()
                };
                wrapped(
                    out,
                    "  ",
                    &format!(
                        "Warning: {} · {reason}{fallback}",
                        skill_path(inventory, skill.id())
                    ),
                )?;
            }
        }
    }
    Ok(())
}

fn render_capabilities(
    out: &mut Text<'_>,
    inventory: &Inventory,
    report: &ReviewReport,
    verbose: bool,
) -> io::Result<()> {
    if report.bodies_reviewed() == 0 {
        return Ok(());
    }
    if report.capabilities().is_empty() {
        if report.packages().is_some() && !verbose {
            return Ok(());
        }
        return writeln!(
            out,
            "\n  No supported capabilities observed in the reviewed bodies."
        );
    }
    writeln!(out, "\n  Capabilities described in SKILL.md")?;
    let names = if verbose {
        inventory
            .inputs()
            .groups()
            .iter()
            .flat_map(|location| &location.skills)
            .map(|skill| (skill.id(), skill.name()))
            .collect::<BTreeMap<_, _>>()
    } else {
        BTreeMap::new()
    };
    let evidence = report
        .capabilities()
        .chunk_by(|a, b| a.capability == b.capability);
    let counts = report
        .capability_counts()
        .filter(|(_, counts)| counts.skills != 0);
    for ((capability, counts), category) in counts.zip(evidence) {
        let label = capability_label(capability);
        let count = counts.skills;
        let instructions = counts.instructions;
        let examples = counts.examples;
        let unit = plural(count, "skill", "skills");
        let detail = match (instructions, examples) {
            (0, _) => " · example only".to_owned(),
            (_, 0) => String::new(),
            (direct, examples) => {
                format!(" · {direct} with instructions · {examples} with examples")
            }
        };
        wrapped(out, "    ", &format!("{label:<26}{count} {unit}{detail}"))?;
        if verbose {
            for evidence in category {
                let name = names.get(&evidence.skill).copied().unwrap_or_default();
                let path = skill_path(inventory, &evidence.skill);
                let kind = match evidence.kind {
                    CapabilityEvidence::Instruction => "direct instruction",
                    CapabilityEvidence::ShellExample => "shell example",
                };
                let more = evidence.additional_lines;
                let repeats = if more == 0 {
                    String::new()
                } else {
                    format!(" · +{more} matching {}", plural(more, "line", "lines"))
                };
                wrapped(
                    out,
                    "      ",
                    &format!("{} · {path}:{}", safe_text(name), evidence.line),
                )?;
                wrapped(out, "        ", &format!("{kind}{repeats}"))?;
            }
        }
    }
    Ok(())
}

pub(super) fn capability_label(capability: Capability) -> &'static str {
    match capability {
        Capability::NetworkAccess => "Network access",
        Capability::ProgramExecution => "Program execution",
        Capability::FileWrites => "File writes",
        Capability::DependencyInstallation => "Dependency installation",
        Capability::CredentialReferences => "Credential references",
    }
}

pub(super) fn render_coverage(
    out: &mut Text<'_>,
    inventory: &Inventory,
    report: &ReviewReport,
    verbose: bool,
    match_links: bool,
) -> io::Result<()> {
    if verbose {
        writeln!(out, "\n  Coverage details")?;
        if report.packages().is_some() {
            writeln!(
                out,
                "    {:<26}{}",
                "Package scope",
                package_review::PACKAGE_SCOPE
            )?;
        }
        let bodies = match report.body_coverage() {
            BodyCoverage::Empty => "None found".into(),
            BodyCoverage::Unavailable => "Unavailable".into(),
            BodyCoverage::Reviewed => {
                format!("{}/{}", report.bodies_reviewed(), report.skill_count())
            }
        };
        writeln!(out, "    {:<26}{bodies}", "Instruction bodies")?;
        let matched = report.reviewed_links().len();
        if matched > 0 {
            let verb = plural(matched, "matches", "match");
            writeln!(
                out,
                "    {:<26}{matched} {verb} an already reviewed location",
                "Shared links"
            )?;
        }
        let unverified = report.unverified_links();
        if unverified > 0 {
            writeln!(out, "    {:<26}{unverified}", "Unverified links")?;
        }
        if !report.gaps().is_empty() {
            writeln!(out, "    {:<26}{}", "Skipped entries", report.gaps().len())?;
        }
        if report.packages().is_none() {
            writeln!(out, "    {:<26}Not analyzed", "Companion scripts")?;
        }
        writeln!(out, "    {:<26}Outside this scan", "Plugin skills")?;
    } else if !report.reviewed_links().is_empty() {
        let matched = report.reviewed_links().len();
        out.line(
            "  ",
            &format!(
                "Shared links: {matched} {} an already reviewed location",
                plural(matched, "matches", "match")
            ),
        )?;
    }
    for gap in report.gaps() {
        let path = gap.source().map_or_else(
            || "Project".into(),
            |source| location(inventory, source, gap.relative_path()),
        );
        if match_links && gap.reason == SkipReason::Input(InputIssue::Link) {
            if verbose {
                wrapped(
                    out,
                    "    ",
                    &format!("{path} · Unverified link · no supported match"),
                )?;
            } else {
                writeln!(out)?;
                out.tinted(
                    Tone::Warning,
                    "  ",
                    "Warning: Unverified link · no supported match",
                )?;
                out.line("    ", &path)?;
            }
        } else {
            out.tinted(Tone::Warning, "    ", &format!("{path} · {}", gap.reason))?;
        }
    }
    if verbose {
        for link in report.reviewed_links() {
            let path = location(inventory, &link.source, Some(&link.relative_path));
            wrapped(out, "    ", &format!("{path} · Matches reviewed location"))?;
        }
    }
    Ok(())
}

fn render_copies(
    out: &mut Text<'_>,
    inventory: &Inventory,
    comparison: &Comparison,
    pad: &str,
) -> io::Result<()> {
    for (index, variant) in comparison.variants.iter().enumerate() {
        if comparison.variants.len() > 1 {
            writeln!(out, "{pad}Body {}", index + 1)?;
        }
        for skill in variant {
            wrapped(out, pad, &skill_path(inventory, skill))?;
        }
    }
    for skill in &comparison.unknown {
        wrapped(
            out,
            pad,
            &format!("{} · unknown", skill_path(inventory, skill)),
        )?;
    }
    Ok(())
}

pub(super) fn skill_path(inventory: &Inventory, skill: &SkillId) -> String {
    location(inventory, &skill.source, Some(&skill.relative_path))
}

fn location(inventory: &Inventory, source: &SourceId, path: Option<&str>) -> String {
    let scope = scope_name(source.scope);
    let Some(location) = inventory.inputs().source(source) else {
        return scope.into();
    };
    let label = safe_text(&location.label);
    match path {
        Some(path) => format!("{scope:<7}  {label}/{}", safe_text(path)),
        None => format!("{scope:<7}  {label}"),
    }
}
