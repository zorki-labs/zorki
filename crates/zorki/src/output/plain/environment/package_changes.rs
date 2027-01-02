use crate::output::plain::Text;
use std::io::{self, Write};

use zorki_core::environment::{
    Baseline, CapabilityChange, CapabilitySource, Change, Changes, PackageChange, PackageChanges,
    ScriptChange, SkillField,
};
use zorki_core::evidence::{Capability, CodeEvidence, CodeMatch, TextEvidence};
use zorki_core::skill_package::PackageReport;

use super::super::package_review::PACKAGE_SCOPE;
use super::super::review::capability_label;
use super::{
    SkillLocationLabels, coverage_summary, package_path, render_baseline, render_comparison_gaps,
    render_finding_changes, render_finding_summary, render_mcp_changes, safe_text, wrapped,
};

pub(super) fn render(
    out: &mut Text<'_>,
    scope: &str,
    baseline: &Baseline,
    report: &Changes<'_>,
    packages: &PackageChanges<'_>,
    labels: SkillLocationLabels<'_>,
    verbose: bool,
) -> io::Result<()> {
    out.heading(format_args!("Zorki · Package changes · {scope}"))?;
    coverage_summary(out, report, packages.limited())?;
    render_summary(out, packages)?;
    render_finding_summary(out, report)?;
    if out.quiet() {
        return super::render_mcp_summary(out, report);
    }
    if report.partial() {
        render_comparison_gaps(out, report, labels)?;
        if packages.limited() {
            writeln!(
                out,
                "  Possible code outside this comparison was not analyzed."
            )?;
        }
    } else if packages.limited() {
        let (before, now) = packages.unread_code();
        if before {
            writeln!(
                out,
                "  The baseline contains possible code that was not analyzed."
            )?;
        }
        if now {
            writeln!(
                out,
                "  To list current files, run review --packages with the same scope."
            )?;
        }
    }
    writeln!(out, "  Package scope: {PACKAGE_SCOPE}")?;
    if !packages.code_comparable() {
        writeln!(
            out,
            "  Script capabilities are incomparable across analyzer versions."
        )?;
    }
    if !packages.manifest_comparable() {
        writeln!(
            out,
            "  Manifest capabilities are incomparable across analyzer versions."
        )?;
    }
    if !report.partial()
        && packages.skills().is_empty()
        && report.mcp().is_empty()
        && report.new_findings().is_empty()
        && report.no_longer_observed().is_empty()
    {
        writeln!(out, "\n  No changes in the supported evidence.")?;
    }
    render_finding_changes(out, report, labels, verbose)?;
    for package in packages.skills() {
        render_skill(
            out,
            package,
            labels,
            packages.manifest_comparable(),
            verbose,
        )?;
    }
    render_mcp_changes(out, report, verbose)?;
    if verbose {
        render_baseline(out, baseline, report, labels)?;
        let (old, new) = packages.script_versions();
        wrapped(out, "  ", &format!("Script analyzer · {old} → {new}"))?;
        let (old, new) = packages.manifest_versions();
        wrapped(
            out,
            "  ",
            &format!("Manifest capability analyzer · {old} → {new}"),
        )?;
        writeln!(
            out,
            "  Script comparison uses original bytes. SKILL.md uses the normalized body."
        )?;
    }
    writeln!(
        out,
        "\n  Static observations only. Execution and data transfer are unknown."
    )
}

fn render_summary(out: &mut Text<'_>, packages: &PackageChanges<'_>) -> io::Result<()> {
    for (noun, counts) in [
        (
            "Skills",
            tally(packages.skills().iter().map(|skill| skill.change)),
        ),
        (
            "Scripts",
            tally(
                packages
                    .skills()
                    .iter()
                    .flat_map(|skill| &skill.scripts)
                    .filter_map(|file| file.content),
            ),
        ),
    ] {
        let [added, modified, removed, unknown] = counts;
        out.line("  ", &format!("{noun} · {added} added · {modified} modified · {removed} removed · {unknown} unknown"))?;
    }
    let capabilities = packages
        .skills()
        .iter()
        .flat_map(|skill| &skill.capabilities);
    let [new, _, removed, unknown] = tally(
        capabilities
            .clone()
            .filter(|item| item.source == CapabilitySource::Code)
            .map(|item| item.change),
    );
    writeln!(
        out,
        "  Code capabilities · {new} new · {removed} no longer observed · {unknown} unknown"
    )?;
    let [new, _, removed, unknown] = tally(
        capabilities
            .filter(|item| item.source != CapabilitySource::Code)
            .map(|item| item.change),
    );
    if new + removed + unknown > 0 {
        wrapped(
            out,
            "  ",
            &format!(
                "Manifest capability evidence · {new} new · {removed} no longer observed · {unknown} unknown"
            ),
        )?;
    }
    Ok(())
}

pub(super) fn tally(changes: impl Iterator<Item = Change>) -> [usize; 4] {
    let mut counts = [0; 4];
    for change in changes {
        counts[match change {
            Change::Added => 0,
            Change::Modified => 1,
            Change::Removed => 2,
            Change::Unknown => 3,
        }] += 1;
    }
    counts
}

fn render_skill(
    out: &mut Text<'_>,
    package: &PackageChange<'_>,
    labels: SkillLocationLabels<'_>,
    manifest_comparable: bool,
    verbose: bool,
) -> io::Result<()> {
    let Some(skill) = package.skill() else {
        return Ok(());
    };
    writeln!(out)?;
    wrapped(
        out,
        "  ",
        &format!(
            "{} {} · {}",
            marker(package.change),
            status(Some(package.change)),
            safe_text(skill.name())
        ),
    )?;
    wrapped(out, "    ", &package_path(&skill.id, labels))?;
    writeln!(out, "    SKILL.md body · {}", status(package.body))?;
    for field in &package.fields {
        let change = match field {
            SkillField::Name => "Declared name changed",
            SkillField::Origin => "Local origin evidence changed",
            SkillField::Body => continue,
        };
        writeln!(out, "    {change}")?;
    }
    if verbose {
        for (role, side) in [
            ("Before", package.before),
            ("After", package.after.as_deref()),
        ] {
            if let Some(side) = side {
                let origin = side.origin.as_ref().map_or_else(
                    || "source unknown".to_owned(),
                    |evidence| {
                        super::origin_text(
                            &zorki_core::inventory::Origin::LockFile(evidence.clone()),
                            true,
                        )
                    },
                );
                wrapped(
                    out,
                    "    ",
                    &format!(
                        "{role} · {} · {}",
                        safe_text(side.name()),
                        safe_text(&origin)
                    ),
                )?;
            }
        }
    }
    for file in &package.scripts {
        render_script(out, file)?;
    }
    for item in &package.capabilities {
        render_capability(out, package, item, verbose)?;
    }
    if !manifest_comparable && let Some(current) = package.current {
        render_current_manifest(out, current)?;
    }
    Ok(())
}

fn render_current_manifest(out: &mut Text<'_>, current: &PackageReport) -> io::Result<()> {
    for evidence in current.matched_capabilities() {
        let capability = evidence.capability;
        for source in [CapabilitySource::Instruction, CapabilitySource::Example] {
            if let Some(line) = manifest_line(source, evidence.text) {
                wrapped(
                    out,
                    "    ",
                    &format!(
                        "Current · {} {} · {} · SKILL.md:{line}",
                        capability.id(),
                        capability_label(capability),
                        source_label(source)
                    ),
                )?;
            }
        }
    }
    Ok(())
}

fn render_script(out: &mut Text<'_>, file: &ScriptChange<'_>) -> io::Result<()> {
    let symbol = file.content.map_or("", marker);
    let prefix = if symbol.is_empty() {
        "    ".into()
    } else {
        format!("    {symbol} ")
    };
    wrapped(
        out,
        &prefix,
        &format!(
            "{} · {}",
            safe_text(file.artifact.relative_path()),
            status(file.content)
        ),
    )?;
    for item in &file.capabilities {
        let line = |evidence: &[CodeEvidence]| {
            evidence
                .iter()
                .find(|evidence| evidence.capability == item.capability)
                .map(|evidence| evidence.lines.first)
        };
        let line = if let Some(line) = line(file.evidence) {
            format!(" · current line {line}")
        } else if let Some(line) = line(file.ambiguous) {
            format!(" · ambiguous at line {line}")
        } else {
            String::new()
        };
        wrapped(
            out,
            "      ",
            &format!(
                "{} {} · Code in this file{line}",
                marker(item.change),
                item.capability.id()
            ),
        )?;
    }
    for item in file.evidence.iter().filter(|evidence| {
        !file
            .capabilities
            .iter()
            .any(|change| change.capability == evidence.capability)
    }) {
        wrapped(
            out,
            "      ",
            &format!(
                "{} · current line {}",
                item.capability.id(),
                item.lines.first
            ),
        )?;
    }
    Ok(())
}

fn render_capability(
    out: &mut Text<'_>,
    package: &PackageChange<'_>,
    item: &CapabilityChange,
    verbose: bool,
) -> io::Result<()> {
    let source = source_label(item.source);
    wrapped(
        out,
        "    ",
        &format!(
            "{} {} {} · {source}",
            marker(item.change),
            item.capability.id(),
            capability_label(item.capability)
        ),
    )?;
    let Some(current) = package.current else {
        return Ok(());
    };
    let evidence = current.sources(item.capability);
    let text_line = manifest_line(item.source, evidence.text);
    let code_match = (item.source == CapabilitySource::Code).then(|| evidence.code_match());
    let code_observed = code_match == Some(CodeMatch::Observed);
    let code_ambiguous = code_match == Some(CodeMatch::Ambiguous);
    if verbose {
        let transition = match item.change {
            Change::Added => "not observed → observed",
            Change::Removed => "observed → not observed",
            Change::Unknown if code_observed || text_line.is_some() => "unknown → observed",
            Change::Unknown if code_ambiguous => "current evidence is ambiguous",
            _ => "observed → unknown",
        };
        writeln!(out, "      {source} · {transition}")?;
    }
    if code_observed || code_ambiguous {
        let kind = if code_observed { "Code" } else { "Candidate" };
        for location in evidence.code_locations() {
            wrapped(
                out,
                "      ",
                &format!(
                    "{kind} · {}:{}",
                    safe_text(location.path),
                    location.lines.first
                ),
            )?;
        }
    }
    if code_ambiguous {
        writeln!(
            out,
            "      A tracked name may have been reassigned before this call."
        )?;
    }
    if code_observed {
        let instruction = match evidence.text {
            TextEvidence::Direct(line)
            | TextEvidence::DirectAndExample {
                instruction: line, ..
            } => format!("Direct instruction · SKILL.md:{}", line.first),
            TextEvidence::ExampleOnly(line) => format!(
                "Markdown example · SKILL.md:{} · No matching direct instruction detected",
                line.first
            ),
            TextEvidence::Unknown(_) => "Instruction evidence is unknown".into(),
            TextEvidence::Absent => "No matching direct instruction detected".into(),
        };
        wrapped(out, "      ", &instruction)?;
        if item.change == Change::Added && item.capability == Capability::NetworkAccess {
            writeln!(
                out,
                "      Check why the updated script needs network access."
            )?;
        }
    }
    if let Some(line) = text_line {
        writeln!(out, "      SKILL.md:{line}")?;
    }
    Ok(())
}

fn source_label(source: CapabilitySource) -> &'static str {
    match source {
        CapabilitySource::Code => "Code",
        CapabilitySource::Instruction => "Direct instruction",
        CapabilitySource::Example => "Markdown example",
    }
}

fn manifest_line(source: CapabilitySource, evidence: TextEvidence) -> Option<usize> {
    match (source, evidence) {
        (
            CapabilitySource::Instruction,
            TextEvidence::Direct(line)
            | TextEvidence::DirectAndExample {
                instruction: line, ..
            },
        )
        | (
            CapabilitySource::Example,
            TextEvidence::ExampleOnly(line) | TextEvidence::DirectAndExample { example: line, .. },
        ) => Some(line.first),
        _ => None,
    }
}

fn status(change: Option<Change>) -> &'static str {
    match change {
        Some(Change::Added) => "Added",
        Some(Change::Modified) => "Modified",
        Some(Change::Removed) => "Removed",
        Some(Change::Unknown) => "Unknown",
        None => "Unchanged",
    }
}

fn marker(change: Change) -> &'static str {
    match change {
        Change::Added => "+",
        Change::Removed => "−",
        Change::Modified => "~",
        Change::Unknown => "?",
    }
}
