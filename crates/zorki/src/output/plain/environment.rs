use crate::output::plain::Text;
mod package_changes;

use std::io::{self, Write};

use zorki_core::coverage::InspectionReason as Reason;
use zorki_core::coverage::{Coverage, InspectionTarget, Problem};
use zorki_core::environment::{
    Area, Baseline, Change, Changes, FindingDelta, FindingTarget, Gap, LocationState, McpChange,
    McpSetting, McpState, SkillChange, SkillField,
};
use zorki_core::inventory::{InputIssue, SkillId, SourceId};

use crate::discovery::SkillLocationLabels;
use zorki_core::mcp::{ChangeKind, Server};
use zorki_core::rules::{RULESET, rule};

use super::inventory::{origin_text, safe_text, scope_name, wrapped};
use super::layout::Tone;
use super::{enabled_label, rule_label, transport_label};

pub(crate) fn scope_label(user_only: bool) -> &'static str {
    if user_only {
        "User only"
    } else {
        "User + Project"
    }
}

pub(crate) fn render_changes(
    out: &mut Text<'_>,
    scope: &str,
    baseline: &Baseline,
    report: &Changes<'_>,
    labels: SkillLocationLabels<'_>,
    verbose: bool,
) -> io::Result<()> {
    if let Some(packages) = &report.packages() {
        return package_changes::render(out, scope, baseline, report, packages, labels, verbose);
    }
    out.heading(format_args!("Zorki · Environment changes · {scope}"))?;
    coverage_summary(out, report, false)?;
    wrapped(
        out,
        "  ",
        &format!(
            "Changes · {} added · {} modified · {} removed · {} unknown",
            report.count(Change::Added),
            report.count(Change::Modified),
            report.count(Change::Removed),
            report.count(Change::Unknown),
        ),
    )?;
    writeln!(
        out,
        "  Skills · {} bodies reviewed",
        report.bodies_reviewed()
    )?;
    render_finding_summary(out, report)?;
    if out.quiet() {
        return render_mcp_summary(out, report);
    }
    if report.partial() {
        render_comparison_gaps(out, report, labels)?;
    } else if report.skills().is_empty()
        && report.mcp().is_empty()
        && report.new_findings().is_empty()
        && report.no_longer_observed().is_empty()
    {
        writeln!(out, "\n  No changes in the supported evidence.")?;
    }

    render_finding_changes(out, report, labels, verbose)?;
    for change in report.skills() {
        render_skill(out, change, labels, verbose)?;
    }
    render_mcp_changes(out, report, verbose)?;
    if verbose {
        render_baseline(out, baseline, report, labels)?;
    }
    writeln!(
        out,
        "\n  Static observations only. Execution and data transfer are unknown."
    )
}

fn coverage_summary(out: &mut Text<'_>, report: &Changes<'_>, limited: bool) -> io::Result<()> {
    if report.partial() {
        let gaps = report.gaps().len();
        let detail = (gaps > 0).then(|| {
            format!(
                "{gaps} coverage {}",
                super::inventory::plural(gaps, "gap", "gaps")
            )
        });
        out.coverage(Coverage::Partial, detail.as_deref())
    } else if limited {
        out.coverage(Coverage::Limited, Some("Possible code was not compared"))
    } else {
        out.coverage(Coverage::Complete, None)
    }
}

fn render_finding_summary(out: &mut Text<'_>, report: &Changes<'_>) -> io::Result<()> {
    if report.findings_comparable() {
        writeln!(
            out,
            "  Review · {} new findings · {} no longer observed",
            report.new_findings().len(),
            report.no_longer_observed().len()
        )
    } else {
        writeln!(
            out,
            "  Review · Findings are incomparable across ruleset versions."
        )
    }
}

fn render_comparison_gaps(
    out: &mut Text<'_>,
    report: &Changes<'_>,
    labels: SkillLocationLabels<'_>,
) -> io::Result<()> {
    render_gaps(out, report.gaps(), labels)?;
    if report
        .gaps()
        .iter()
        .any(|gap| gap.reason() == Reason::BaselineSourceNotChecked)
    {
        let current = if report.current_complete() {
            "Complete"
        } else {
            "Partial"
        };
        let profile = if report.packages().is_some() {
            " --packages"
        } else {
            ""
        };
        writeln!(out, "  Current collection: {current}")?;
        wrapped(
            out,
            "  ",
            &format!(
                "To accept the expanded scope after a complete scan, run snapshot{profile} --replace with the same scope."
            ),
        )?;
    }
    Ok(())
}

fn render_mcp_summary(out: &mut Text<'_>, report: &Changes<'_>) -> io::Result<()> {
    let [added, modified, removed, unknown] =
        package_changes::tally(report.mcp().iter().map(|item| item.change));
    out.line(
        "  ",
        &format!(
            "MCP · {added} added · {modified} modified · {removed} removed · {unknown} unknown"
        ),
    )
}

fn render_mcp_changes(out: &mut Text<'_>, report: &Changes<'_>, verbose: bool) -> io::Result<()> {
    for change in report.mcp() {
        render_mcp(out, change, verbose)?;
    }
    Ok(())
}

fn render_finding_changes(
    out: &mut Text<'_>,
    report: &Changes<'_>,
    labels: SkillLocationLabels<'_>,
    verbose: bool,
) -> io::Result<()> {
    for change in report.new_findings() {
        render_finding(out, "NEW", change, labels, verbose)?;
    }
    for change in report.no_longer_observed() {
        render_finding(out, "NO LONGER OBSERVED", change, labels, verbose)?;
    }
    Ok(())
}

fn render_baseline(
    out: &mut Text<'_>,
    baseline: &Baseline,
    report: &Changes<'_>,
    labels: SkillLocationLabels<'_>,
) -> io::Result<()> {
    let (schema, normalization, rules) = baseline.versions();
    writeln!(out, "\nBaseline")?;
    writeln!(
        out,
        "  Schema {schema} · normalization {normalization} · rules {rules} → {RULESET}"
    )?;
    writeln!(
        out,
        "  Created at Unix time {} (UTC)",
        baseline.created_unix()
    )?;
    writeln!(out, "\nSources · baseline → current")?;
    let (old, new) = report.locations();
    for source in old
        .iter()
        .chain(new)
        .map(|location| &location.source)
        .collect::<std::collections::BTreeSet<_>>()
    {
        let status = |locations: &[LocationState]| {
            locations
                .binary_search_by(|location| location.source.cmp(source))
                .ok()
                .map_or_else(
                    || "not checked".into(),
                    |index| locations[index].presence.to_string(),
                )
        };
        wrapped(
            out,
            "  ",
            &format!(
                "{} · {} → {}",
                source_label(source, labels),
                status(old),
                status(new)
            ),
        )?;
    }
    let (old, new) = report.sources();
    for source in old
        .keys()
        .chain(new.keys())
        .collect::<std::collections::BTreeSet<_>>()
    {
        wrapped(
            out,
            "  ",
            &format!(
                "{} MCP · {} → {}",
                source.assistant(),
                mcp_status(old.get(source)),
                mcp_status(new.get(source))
            ),
        )?;
    }
    writeln!(
        out,
        "  skills-lock.json · {} → {}",
        report.lock().0,
        report.lock().1
    )?;
    wrapped(
        out,
        "  ",
        "The comparison covers supported declarations and recognized instruction patterns.",
    )?;
    wrapped(
        out,
        "  ",
        "Lock evidence does not establish authorship or package integrity.",
    )?;
    Ok(())
}

pub(crate) fn render_gaps(
    out: &mut Text<'_>,
    gaps: &[Gap],
    labels: SkillLocationLabels<'_>,
) -> io::Result<()> {
    for gap in gaps {
        let label = match &gap.area {
            Area::Project => "Project root".into(),
            Area::Skills(source, path) => path.as_ref().map_or_else(
                || source_label(source, labels),
                |path| format!("{}/{}", source_label(source, labels), safe_text(path)),
            ),
            Area::Manifest(skill) => skill_path(skill, labels),
            Area::Mcp(format) => format!("{} MCP", format.assistant()),
            Area::Lock => "Project skills-lock.json".into(),
            Area::Scripts(skill) => format!("{}/scripts", package_path(skill, labels)),
            Area::Script(artifact) => {
                let artifact = artifact.as_borrowed();
                format!(
                    "{}/{}",
                    package_path(artifact.skill(), labels),
                    safe_text(artifact.relative_path())
                )
            }
        };
        let reason = match (gap.inspection_record().target, gap.reason()) {
            (InspectionTarget::ScriptDirectory(_), Reason::Script(Problem::UnavailableName)) => {
                "Some script entry names are unavailable".into()
            }
            (InspectionTarget::Source(_, None), Reason::Input(InputIssue::NotChecked)) => {
                "Source was not checked in the current scan".into()
            }
            (_, reason) => reason.to_string(),
        };
        out.tinted(Tone::Warning, "    ", &format!("{label} · {reason}"))?;
    }
    Ok(())
}

fn render_skill(
    out: &mut Text<'_>,
    change: &SkillChange<'_>,
    labels: SkillLocationLabels<'_>,
    verbose: bool,
) -> io::Result<()> {
    let Some(skill) = change.skill() else {
        return Ok(());
    };
    writeln!(out)?;
    wrapped(
        out,
        "  ",
        &format!(
            "{} {} · Skill · {}",
            marker(change.change),
            kind(change.change),
            safe_text(skill.name())
        ),
    )?;
    wrapped(out, "    ", &skill_path(&skill.id, labels))?;
    for field in &change.fields {
        let label = match field {
            SkillField::Name => "Declared name changed",
            SkillField::Body => "Instruction body changed",
            SkillField::Origin => "Local origin evidence changed",
        };
        writeln!(out, "    {label}")?;
    }
    if verbose {
        for (role, side) in [
            ("Before", change.before),
            ("After", change.after.as_deref()),
        ] {
            if let Some(side) = side {
                let name = side
                    .declared_name
                    .as_deref()
                    .map_or_else(|| "undeclared".into(), safe_text);
                let origin = side.origin.as_ref().map_or_else(
                    || "source unknown".into(),
                    |evidence| {
                        safe_text(&origin_text(
                            &zorki_core::inventory::Origin::LockFile(evidence.clone()),
                            true,
                        ))
                    },
                );
                wrapped(
                    out,
                    "    ",
                    &format!("{role} · declared name {name} · {origin}"),
                )?;
            }
        }
    }
    Ok(())
}

fn render_mcp(out: &mut Text<'_>, change: &McpChange<'_>, verbose: bool) -> io::Result<()> {
    writeln!(out)?;
    wrapped(
        out,
        "  ",
        &format!(
            "{} {} · MCP · {}",
            marker(change.change),
            kind(change.change),
            safe_text(change.name)
        ),
    )?;
    wrapped(
        out,
        "    ",
        &format!(
            "{} · {}",
            change.source.assistant(),
            crate::evidence::lookup_key(change.source, change.name)
        ),
    )?;
    for setting in &change.settings {
        let message = match setting {
            McpSetting::Declaration(ChangeKind::ToolRuleChanged(tool)) => {
                let before = change
                    .before
                    .and_then(|server| server.tools.get(tool))
                    .copied();
                let after = change
                    .after
                    .and_then(|server| server.tools.get(tool))
                    .copied();
                format!(
                    "Tool {} · {} → {}",
                    safe_text(tool),
                    rule_label(before),
                    rule_label(after)
                )
            }
            McpSetting::Declaration(ChangeKind::ServerEnabled) => {
                "Declared server became enabled".into()
            }
            McpSetting::Declaration(ChangeKind::ServerDisabled) => {
                "Declared server became disabled".into()
            }
            McpSetting::Declaration(ChangeKind::AllowListChanged) => {
                "Allow-list presence changed".into()
            }
            McpSetting::Declaration(ChangeKind::TransportChanged) => {
                "Transport category changed".into()
            }
            McpSetting::EnabledDeclaration => "Explicit enabled setting changed".into(),
            McpSetting::DenyList => "Deny-list presence changed".into(),
            McpSetting::Declaration(_) => continue,
        };
        wrapped(out, "    ", &message)?;
    }
    if verbose {
        for (role, side) in [("Before", change.before), ("After", change.after)] {
            if let Some(side) = side {
                render_server(out, role, side, change.change != Change::Modified)?;
            }
        }
    }
    Ok(())
}

fn render_server(
    out: &mut Text<'_>,
    role: &str,
    server: &Server,
    all_tools: bool,
) -> io::Result<()> {
    let explicit = server
        .enabled
        .map_or("absent", |enabled| if enabled { "true" } else { "false" });
    let present = |value| if value { "present" } else { "absent" };
    wrapped(
        out,
        "    ",
        &format!(
            "{role} · {} · enabled setting {explicit} · {}",
            enabled_label(server),
            transport_label(server.transport),
        ),
    )?;
    writeln!(
        out,
        "      Allow list {} · deny list {}",
        present(server.has_allow_list),
        present(server.has_deny_list)
    )?;
    if all_tools {
        for (name, rule) in &server.tools {
            wrapped(
                out,
                "      ",
                &format!("{} · {}", safe_text(name), rule_label(Some(*rule))),
            )?;
        }
    }
    Ok(())
}

fn render_finding(
    out: &mut Text<'_>,
    status: &str,
    change: &FindingDelta<'_>,
    labels: SkillLocationLabels<'_>,
    verbose: bool,
) -> io::Result<()> {
    let finding = change.finding;
    let rule = rule(&finding.rule);
    let symbol = if status == "NEW" { "+" } else { "-" };
    let tone = if status == "NEW" {
        Tone::Warning
    } else {
        Tone::Observation
    };
    writeln!(out)?;
    out.tinted(
        tone,
        "  ",
        &format!(
            "{symbol} {status}  {}  {}",
            finding.rule,
            rule.map_or("Instruction observation", |rule| rule.title)
        ),
    )?;
    match &finding.target {
        FindingTarget::Skill(skill) => {
            let path = skill_path(skill, labels);
            let line = change
                .line
                .map_or_else(String::new, |line| format!(":{line}"));
            wrapped(out, "    ", &format!("{path}{line}"))?;
        }
        FindingTarget::SameName { members, .. } => {
            for member in members {
                wrapped(out, "    ", &skill_path(member, labels))?;
            }
        }
    }
    if let Some(rule) = rule {
        if status == "NEW" {
            wrapped(out, "    ", rule.recommendation)?;
            out.help(rule.id.as_str())?;
        }
        if verbose {
            wrapped(out, "    ", &format!("Limit: {}", rule.limitation))?;
        }
    }
    Ok(())
}

fn mcp_status(source: Option<&McpState>) -> String {
    source.map_or_else(
        || "not checked".into(),
        |source| {
            if source.presence == zorki_core::environment::Presence::Present
                && !source.has_server_section
            {
                "server section absent".into()
            } else {
                source.presence.to_string()
            }
        },
    )
}

fn kind(change: Change) -> &'static str {
    match change {
        Change::Added => "ADDED",
        Change::Modified => "MODIFIED",
        Change::Removed => "REMOVED",
        Change::Unknown => "UNKNOWN",
    }
}

fn marker(change: Change) -> &'static str {
    match change {
        Change::Added => "+",
        Change::Modified => "~",
        Change::Removed => "-",
        Change::Unknown => "?",
    }
}

fn skill_path(id: &SkillId, labels: SkillLocationLabels<'_>) -> String {
    format!(
        "{}/{}",
        source_label(&id.source, labels),
        safe_text(&id.relative_path)
    )
}

fn package_path(id: &SkillId, labels: SkillLocationLabels<'_>) -> String {
    let relative = id
        .relative_path
        .strip_suffix("/SKILL.md")
        .unwrap_or(&id.relative_path);
    format!(
        "{}/{}",
        source_label(&id.source, labels),
        safe_text(relative)
    )
}

fn source_label(source: &SourceId, labels: SkillLocationLabels<'_>) -> String {
    let path = labels.path(source).unwrap_or_else(|| ".".to_owned());
    format!("{:<7}  {}", scope_name(source.scope), safe_text(&path))
}
