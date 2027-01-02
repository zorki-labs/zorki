use std::io::{self, Write};

use zorki_core::coverage::Coverage;
use zorki_core::inventory::{
    ConfigurationIssue, InputIssue, Inventory, LockMatch, LockStatus, MetadataIssue, Origin,
    ProjectScope, Scope, Skill, SkillId, SkillLocation, SourceKind,
};

use super::Text;
use super::layout::Tone;
pub(super) use super::layout::safe_text;
use super::{render_servers, render_warnings};

pub(crate) fn render_summary(out: &mut Text<'_>, inventory: &Inventory) -> io::Result<()> {
    let scope = match inventory.project() {
        ProjectScope::WorkingDirectory => "User + current project",
        ProjectScope::Selected => "User + selected project",
        ProjectScope::UserOnly => "User only",
        ProjectScope::SameAsHome => "User only (current project is home)",
        ProjectScope::Unavailable(_) => "User + current project (unavailable)",
        ProjectScope::NotChecked => "Selected package only",
    };
    out.heading(format_args!("Zorki · Local environment · {scope}"))?;
    inventory_coverage(out, inventory)?;
    render_counts(
        out,
        inventory.configuration_count(),
        inventory.skill_count(),
        inventory.server_count(),
    )?;
    if let ProjectScope::Unavailable(issue) = inventory.project() {
        writeln!(out, "  Project: {issue}")?;
    }
    if inventory.partial_coverage() && !out.quiet() {
        out.line("  ", "Run 'zorki list' for source warnings.")?;
    }
    if out.quiet() {
        return Ok(());
    }
    writeln!(out)?;
    for line in [
        "zorki list          Show discovered sources and Skills",
        "zorki review        Review Skill instructions",
        "zorki inspect DIR   Inspect one local Skill before installation",
    ] {
        out.line("  ", line)?;
    }
    Ok(())
}

fn inventory_coverage(out: &mut Text<'_>, inventory: &Inventory) -> io::Result<()> {
    if inventory.partial_coverage() {
        let configs = inventory
            .assistants()
            .iter()
            .filter(|candidate| {
                !matches!(candidate.result, Ok(_) | Err(ConfigurationIssue::Missing))
            })
            .count();
        let explanation = if configs == 0 {
            "Skill discovery or origin evidence is incomplete".into()
        } else {
            format!(
                "{configs} assistant {} unavailable or invalid",
                plural(configs, "source", "sources")
            )
        };
        out.coverage(Coverage::Partial, Some(&explanation))
    } else {
        out.coverage(Coverage::Complete, Some("Discovery only"))
    }
}

fn render_counts(
    out: &mut Text<'_>,
    configs: usize,
    skills: usize,
    servers: usize,
) -> io::Result<()> {
    wrapped(
        out,
        "  ",
        &format!(
            "{configs} assistant configuration {} · {skills} {} · {servers} MCP {}",
            plural(configs, "file", "files"),
            plural(skills, "skill", "skills"),
            plural(servers, "server", "servers"),
        ),
    )
}

pub(crate) fn render_inventory(
    out: &mut Text<'_>,
    inventory: &Inventory,
    verbose: bool,
) -> io::Result<()> {
    let skills = inventory.skill_count();
    let servers = inventory.server_count();
    let scope = match inventory.project() {
        ProjectScope::UserOnly => "User only",
        ProjectScope::WorkingDirectory => "User and current directory (.)",
        ProjectScope::Selected => "User and the selected project (--project)",
        ProjectScope::SameAsHome => "User only. The project root is the home directory.",
        ProjectScope::Unavailable(_) => "User and the requested project (unavailable)",
        ProjectScope::NotChecked => "Selected package only",
    };
    out.heading(format_args!("Zorki · Local inventory"))?;
    inventory_coverage(out, inventory)?;
    render_counts(out, inventory.configuration_count(), skills, servers)?;
    out.tinted(Tone::Metadata, "  ", &format!("Scope: {scope}"))?;
    if let ProjectScope::Unavailable(issue) = inventory.project() {
        writeln!(out, "  Project: {issue}")?;
    }

    if out.quiet() {
        let warnings = inventory
            .assistants()
            .iter()
            .filter_map(|source| source.result.as_ref().ok())
            .map(|report| report.after().warnings.len())
            .sum::<usize>();
        out.line(
            "  ",
            &format!(
                "{warnings} configuration {} · {} same-name groups",
                plural(warnings, "warning", "warnings"),
                inventory.same_names().len()
            ),
        )?;
        return Ok(());
    }
    writeln!(out, "\nAssistant configurations")?;
    for candidate in inventory.assistants() {
        let location = format!("{} | {}", candidate.format.assistant(), candidate.location);
        match &candidate.result {
            Ok(report) => {
                let snapshot = report.after();
                let section = candidate.format.server_section();
                let status = if !snapshot.has_server_section {
                    format!("File found · Section {section} absent")
                } else if snapshot.servers.is_empty() {
                    format!("File found · Section {section} is empty")
                } else {
                    let count = snapshot.servers.len();
                    format!(
                        "File found · {count} MCP {}",
                        plural(count, "server", "servers")
                    )
                };
                if verbose {
                    out.line("  ", &location)?;
                    out.line("    ", &status)?;
                } else {
                    out.line("  ", &format!("{location} · {status}"))?;
                }
                if snapshot.servers.is_empty() {
                    render_warnings(out, snapshot.format, &snapshot.warnings)?;
                }
            }
            Err(error @ (ConfigurationIssue::Invalid(_) | ConfigurationIssue::TooLarge)) => {
                out.tinted(
                    Tone::Warning,
                    "  ",
                    &format!("{location} · File found · {error}"),
                )?;
            }
            Err(ConfigurationIssue::Missing) if !verbose => {
                out.line("  ", &format!("{location} · File not found"))?
            }
            Err(error) => {
                out.line("  ", &location)?;
                out.tinted(Tone::Warning, "    ", &error.to_string())?;
            }
        }
    }

    writeln!(out, "\nSkills by source")?;
    let mut scope = None;
    for location in inventory.inputs().groups() {
        let source = location.source.scope;
        if scope != Some(source) {
            scope = Some(source);
            out.tinted(Tone::Heading, "  ", scope_name(source))?;
        }
        render_location(out, location, verbose)?;
    }

    writeln!(out, "\nMCP declarations")?;
    if servers == 0 {
        writeln!(out, "  0 MCP servers")?;
    }
    for candidate in inventory.assistants() {
        if let Ok(report) = &candidate.result {
            let snapshot = report.after();
            if !snapshot.servers.is_empty() {
                writeln!(
                    out,
                    "  {} | {}",
                    candidate.format.assistant(),
                    candidate.location
                )?;
                render_servers(out, snapshot, None)?;
                render_warnings(out, snapshot.format, &snapshot.warnings)?;
            }
        }
    }

    if !inventory.same_names().is_empty() || !matches!(inventory.lock(), LockStatus::NotChecked) {
        writeln!(out, "\nReview")?;
    }
    for group in inventory.same_names() {
        let locations = group.location_count();
        wrapped(
            out,
            "  ",
            &format!(
                "Same name: {} occurs in {locations} {} ({} manifests).",
                safe_text(&group.name),
                plural(locations, "location", "locations"),
                group.skills.len()
            ),
        )?;
        if verbose {
            for id in &group.skills {
                if let Some(location) = inventory
                    .inputs()
                    .groups()
                    .iter()
                    .find(|location| location.source == id.source)
                {
                    wrapped(
                        out,
                        "    ",
                        &format!(
                            "{} · {}",
                            scope_name(location.source.scope),
                            display_path(location, id)
                        ),
                    )?;
                }
            }
        }
    }
    render_lock(out, inventory.lock())?;
    for note in [
        "Script counts cover regular files directly inside scripts/.",
        "Active Skill selection and script execution are unknown.",
        "Configuration files do not establish installation or runtime access.",
    ] {
        out.tinted(Tone::Metadata, "  ", note)?;
    }
    if skills == 0 && servers == 0 {
        writeln!(out, "  Inspect a file or open the synthetic demo")?;
        writeln!(out, "    zorki scan ./config.toml")?;
        writeln!(out, "    zorki demo")?;
    }
    Ok(())
}

fn render_location(out: &mut Text<'_>, location: &SkillLocation, verbose: bool) -> io::Result<()> {
    let count = location.skills.len();
    let title = safe_text(&location.label);
    match location.status {
        Ok(()) => wrapped(
            out,
            "    ",
            &format!("{title} · {count} {}", plural(count, "skill", "skills")),
        )?,
        Err(issue) => out.tinted(Tone::Metadata, "    ", &format!("{title} · {issue}"))?,
    }
    if location.status.is_ok()
        && matches!(
            location.source.kind,
            SourceKind::CodexHome | SourceKind::CodexSystem
        )
    {
        writeln!(
            out,
            "    Codex home location. Loading support is unverified."
        )?;
    }
    for skill in &location.skills {
        render_skill(out, skill, location, verbose)?;
    }
    for notice in &location.notices {
        let path = notice
            .relative_path
            .as_deref()
            .map_or_else(String::new, |path| format!(" · {}", safe_text(path)));
        out.tinted(
            Tone::Warning,
            "    ",
            &format!("Warning: {}{path}", notice.issue),
        )?;
    }
    Ok(())
}

fn render_skill(
    out: &mut Text<'_>,
    skill: &Skill,
    location: &SkillLocation,
    verbose: bool,
) -> io::Result<()> {
    let name = safe_text(skill.name());
    let origin = origin_text(skill.origin(), verbose);
    let scripts = match skill.resources().scripts {
        Ok(count) => format!("{count} {}", plural(count, "script", "scripts")),
        Err(_) => "script count unknown".into(),
    };
    if verbose {
        wrapped(out, "    ", &name)?;
        wrapped(
            out,
            "      ",
            &format!("Path: {}", display_path(location, skill.id())),
        )?;
        if let Some(description) = &skill.description() {
            wrapped(
                out,
                "      ",
                &format!("Description: {}", safe_text(description)),
            )?;
        }
        wrapped(out, "      ", &format!("Origin: {origin}"))?;
        wrapped(
            out,
            "      ",
            &format!(
                "Resources: {scripts} · references {} · assets {}",
                presence(skill.resources().references),
                presence(skill.resources().assets)
            ),
        )?;
    } else {
        wrapped(out, "    ", &format!("{name} · {origin} · {scripts}"))?;
    }
    for issue in skill.metadata() {
        let warning = match issue {
            MetadataIssue::Read(issue) => format!("SKILL.md: {issue}"),
            MetadataIssue::MissingFrontmatter => {
                "YAML frontmatter missing. Using directory name.".into()
            }
            MetadataIssue::InvalidFrontmatter => {
                "YAML frontmatter invalid or outside parser limits. Using directory name.".into()
            }
            MetadataIssue::MissingName => "Name missing. Using directory name.".into(),
            MetadataIssue::InvalidName => "Name invalid. Using directory name.".into(),
            MetadataIssue::NameMismatch => "Declared name differs from directory name.".into(),
            MetadataIssue::MissingDescription if !verbose => continue,
            MetadataIssue::MissingDescription => "Description missing.".into(),
            MetadataIssue::InvalidDescription => "Description has an unsupported value.".into(),
            MetadataIssue::DescriptionOmitted => {
                "Description omitted by the privacy filter.".into()
            }
        };
        wrapped(out, "      ", &format!("Warning: {warning}"))?;
    }
    for (name, issue) in [
        ("scripts", skill.resources().scripts.err()),
        ("references", skill.resources().references.err()),
        ("assets", skill.resources().assets.err()),
    ] {
        if let Some(issue) = issue {
            wrapped(out, "      ", &format!("Warning: {name}/: {issue}"))?;
        }
    }
    Ok(())
}

fn render_lock(out: &mut Text<'_>, status: &LockStatus) -> io::Result<()> {
    if matches!(status, LockStatus::NotChecked) {
        return Ok(());
    }
    render_lock_status(out, status)?;
    if let LockStatus::Read { entries, skipped } = status {
        if *skipped > 0 {
            writeln!(
                out,
                "    Omitted {skipped} {} with unsafe keys.",
                plural(*skipped, "entry", "entries")
            )?;
        }
        for entry in entries {
            let state = match entry.state {
                LockMatch::Matched(_) => continue,
                LockMatch::Ambiguous => "ambiguous association",
                LockMatch::NoSkill => "no detected Skill",
                LockMatch::Unverified => "could not verify under partial coverage",
            };
            wrapped(out, "    ", &format!("{} · {state}", entry.evidence.entry))?;
        }
        writeln!(
            out,
            "  Lock-file evidence does not establish integrity or authorship."
        )?;
    }
    Ok(())
}

pub(super) fn render_lock_status(out: &mut Text<'_>, status: &LockStatus) -> io::Result<()> {
    write!(out, "  skills-lock.json · ")?;
    match status {
        LockStatus::NotChecked => writeln!(out, "Not checked"),
        LockStatus::Unavailable(issue) => writeln!(out, "{issue}"),
        LockStatus::Invalid => writeln!(out, "Invalid lock file"),
        LockStatus::UnsupportedVersion => writeln!(out, "Unsupported lock version"),
        LockStatus::Read { entries, skipped } => {
            let count = entries.len() + skipped;
            writeln!(out, "{count} {}", plural(count, "entry", "entries"))
        }
    }
}

pub(super) fn origin_text(origin: &Origin, verbose: bool) -> String {
    match origin {
        Origin::LockFile(evidence) => {
            let repo = evidence
                .repository
                .as_deref()
                .unwrap_or("repository unknown");
            if verbose {
                let commit = evidence
                    .commit
                    .as_deref()
                    .map_or_else(String::new, |commit| format!(" @ {commit}"));
                format!("{repo}{commit} (lock file, {})", evidence.entry)
            } else {
                format!("{repo} (lock file)")
            }
        }
        Origin::Ambiguous => "origin ambiguous (lock file)".into(),
        Origin::Unverified => "origin unverified (lock file)".into(),
        Origin::NoLockEntry if verbose => "source unknown (no matching lock entry)".into(),
        _ => "source unknown".into(),
    }
}

fn presence(result: Result<bool, InputIssue>) -> &'static str {
    match result {
        Ok(true) => "present",
        Ok(false) => "absent",
        Err(_) => "unknown",
    }
}

pub(super) fn scope_name(scope: Scope) -> &'static str {
    match scope {
        Scope::User => "User",
        Scope::Project => "Project",
    }
}

pub(super) fn plural<'a>(count: usize, one: &'a str, many: &'a str) -> &'a str {
    if count == 1 { one } else { many }
}

fn display_path(location: &SkillLocation, id: &SkillId) -> String {
    safe_text(&format!("{}/{}", location.label, id.relative_path))
}

pub(super) fn wrapped(out: &mut Text<'_>, padding: &str, text: &str) -> io::Result<()> {
    out.line(padding, text)
}
