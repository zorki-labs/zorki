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
use super::package_review;

pub(crate) fn render_review(
    out: &mut Text<'_>,
    inventory: &Inventory,
    report: &ReviewReport,
    verbose: bool,
) -> io::Result<()> {
    let packages = report.packages();
    let summary = packages.map(|packages| packages.summary());
    let title = if packages.is_some() {
        "Skill Package Review"
    } else {
        "Skills Security Review"
    };
    out.heading(format_args!("ZORKI | {title}"))?;
    let scope = match inventory.project() {
        ProjectScope::UserOnly => "User only",
        ProjectScope::SameAsHome => "User only (project is home)",
        ProjectScope::Unavailable(_) => "User + Project (unavailable)",
        ProjectScope::WorkingDirectory | ProjectScope::Selected => "User + Project",
        ProjectScope::NotChecked => "Selected package only",
    };
    let skills = report.skill_count();
    let reviewed = report.bodies_reviewed();
    let findings = report.findings().len();
    if let Some(summary) = summary {
        writeln!(out, "  Scope · {scope}")?;
        wrapped(
            out,
            "  ",
            &format!(
                "{skills} {} · {reviewed} {} reviewed · {} {} inspected · {findings} security {}",
                plural(skills, "skill", "skills"),
                plural(reviewed, "body", "bodies"),
                summary.inspected,
                plural(summary.inspected, "script", "scripts"),
                plural(findings, "finding", "findings"),
            ),
        )?;
    } else {
        wrapped(
            out,
            "  ",
            &format!(
                "{scope} · {skills} {} · {reviewed} {} reviewed · {findings} {}",
                plural(skills, "skill", "skills"),
                plural(reviewed, "body", "bodies"),
                plural(findings, "finding", "findings"),
            ),
        )?;
    }
    if out.quiet() {
        writeln!(out, "  Coverage: {:?}", report.coverage())?;
        if let Some(summary) = summary {
            writeln!(
                out,
                "  {} code capabilities to review · {} ambiguous candidates",
                summary.observed_pairs(),
                summary.ambiguous_pairs()
            )?;
        }
        return writeln!(
            out,
            "  {} skipped entries · {} unverified links",
            report.gaps().len(),
            report.unverified_links()
        );
    }
    writeln!(out, "  Ruleset {} · {RULE_COUNT} rules", report.ruleset())?;
    if summary.is_some() {
        writeln!(out, "  Script analyzer {ANALYZER}")?;
    }

    for finding in report.findings() {
        let rule = finding.rule();
        writeln!(out)?;
        wrapped(
            out,
            "  ",
            &format!(
                "{:<6}  {}  {}  ·  confidence {}",
                rule.priority,
                rule.id,
                safe_text(finding.name()),
                rule.confidence,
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
        if verbose {
            wrapped(out, "    ", &format!("Limit: {}", rule.limitation))?;
        }
    }

    render_capabilities(out, inventory, report, verbose)?;
    if let Some(packages) = packages {
        package_review::render_observations(out, inventory, packages, verbose)?;
    }
    render_coverage(out, inventory, report, verbose)?;
    if let Some(packages) = packages {
        package_review::render_coverage(out, inventory, packages, verbose)?;
    }
    if skills == 0 && report.gaps().is_empty() {
        writeln!(out, "\n  No Skills found in the selected locations.")?;
    } else if reviewed == 0 {
        writeln!(out, "\n  No instruction bodies could be reviewed.")?;
    } else if findings == 0 {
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

    for source in inventory.inputs().groups() {
        for skill in &source.skills {
            for issue in skill.metadata() {
                let warning = match issue {
                    MetadataIssue::MissingFrontmatter => {
                        "YAML frontmatter missing. Using directory name."
                    }
                    MetadataIssue::InvalidFrontmatter => {
                        "YAML frontmatter invalid or outside parser limits. Using directory name."
                    }
                    MetadataIssue::MissingName if verbose => "Name missing. Using directory name.",
                    MetadataIssue::InvalidName if verbose => "Name invalid. Using directory name.",
                    MetadataIssue::NameMismatch if verbose => {
                        "Declared name differs from directory name."
                    }
                    _ => continue,
                };
                wrapped(
                    out,
                    "  ",
                    &format!("Warning: {} · {warning}", skill_path(inventory, skill.id())),
                )?;
            }
        }
    }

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
    if packages.is_some() {
        writeln!(
            out,
            "\n  Execution, recipients and data transfer remain unknown."
        )
    } else {
        writeln!(
            out,
            "\n  Static observations only. Permissions, execution and transfers are unknown."
        )
    }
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

fn render_coverage(
    out: &mut Text<'_>,
    inventory: &Inventory,
    report: &ReviewReport,
    verbose: bool,
) -> io::Result<()> {
    if report.coverage() == Coverage::Complete {
        writeln!(out, "\n  Coverage")?;
    } else if report.coverage() == Coverage::Limited {
        writeln!(out, "\n  Coverage: {}", package_review::LIMITED)?;
    } else {
        writeln!(out, "\n  Coverage: Partial")?;
    }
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
        BodyCoverage::Reviewed => format!("{}/{}", report.bodies_reviewed(), report.skill_count()),
    };
    writeln!(out, "    {:<26}{bodies}", "Instruction bodies")?;
    let matched = report.reviewed_links().len();
    let unverified = report.unverified_links();
    if matched > 0 {
        let verb = plural(matched, "matches", "match");
        writeln!(
            out,
            "    {:<26}{matched} {verb} an already reviewed location",
            "Shared links"
        )?;
    }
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
    for gap in report.gaps() {
        let path = gap.source().map_or_else(
            || "Project".into(),
            |source| location(inventory, source, gap.relative_path()),
        );
        if gap.reason == SkipReason::Input(InputIssue::Link) {
            wrapped(
                out,
                "    ",
                &format!("{path} · Unverified link · no supported match"),
            )?;
        } else {
            wrapped(out, "    ", &format!("{path} · {}", gap.reason))?;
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
