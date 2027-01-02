use crate::output::plain::Text;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};

use zorki_core::coverage::CodeCoverage;
use zorki_core::evidence::Capability;
use zorki_core::evidence::{CodeMatch, Lines, TextEvidence};
use zorki_core::inventory::Inventory;
use zorki_core::skill_package::{
    CapabilitySources, OutsideCode, OutsideKind, PackageFiles, PackageReview, PackageSummary,
    Script, ScriptOutcome,
};

use super::inventory::{plural, safe_text, wrapped};
use super::layout::Tone;
use super::review::{capability_label, skill_path};

/// Part of each package that review and comparison cover.
pub(super) const PACKAGE_SCOPE: &str = "SKILL.md and direct scripts/ entries";

pub(super) fn render_coverage_counts(
    out: &mut Text<'_>,
    summary: &PackageSummary,
) -> io::Result<()> {
    for (label, count) in [
        ("Partially inspected", summary.incomplete),
        ("Scripts skipped", summary.skipped),
        ("Possible unread code", summary.unanalyzed),
        ("Unsupported extensions", summary.unsupported),
        ("Nested directories", summary.nested),
        ("No scripts directory", summary.absent),
        ("Empty scripts directory", summary.empty),
        ("Unavailable package inputs", summary.unavailable),
    ] {
        if count != 0 {
            writeln!(out, "    {label:<26}{count}")?;
        }
    }
    Ok(())
}

pub(super) fn render_observations(
    out: &mut Text<'_>,
    inventory: &Inventory,
    packages: &PackageReview,
    verbose: bool,
    show_paths: bool,
) -> io::Result<()> {
    let summary = packages.summary();
    if summary.observed_pairs() == 0
        && summary.ambiguous_pairs() == 0
        && summary.has_complete_scripts()
    {
        writeln!(
            out,
            "\n  No supported operations recognized in the inspected scripts."
        )?;
    }
    let names: BTreeMap<_, _> = inventory
        .inputs()
        .groups()
        .iter()
        .flat_map(|location| &location.skills)
        .map(|skill| (skill.id(), skill.name()))
        .collect();
    let shared_names: BTreeSet<_> = inventory
        .same_names()
        .iter()
        .map(|group| group.name.as_str())
        .collect();
    for entry in packages.packages() {
        let sources = entry.matched_capabilities();
        if sources.len() == 0 {
            continue;
        }
        let name = names.get(&entry.skill()).copied().unwrap_or_default();
        let path = (show_paths || verbose || shared_names.contains(name))
            .then(|| skill_path(inventory, entry.skill()));
        for sources in sources {
            let capability = sources.capability;
            render_capability_header(out, &sources, Some(name))?;
            if let Some(path) = &path {
                wrapped(out, "    ", path)?;
            }
            render_sources(out, &sources)?;
            if sources.code_match() == CodeMatch::Observed && sources.text.lacks_direct() {
                wrapped(out, "    ", capability_check(capability))?;
            }
            out.help(capability.id())?;
        }
    }
    if verbose {
        wrapped(
            out,
            "  ",
            "These static patterns cover selected Python and shell operations. Matching text and code provide separate observations.",
        )?;
    }
    Ok(())
}

pub(super) fn render_capability_header(
    out: &mut Text<'_>,
    sources: &CapabilitySources<'_>,
    name: Option<&str>,
) -> io::Result<()> {
    let (tone, label) = match sources.code_match() {
        CodeMatch::Observed => (Tone::Observation, "review"),
        CodeMatch::Ambiguous => (Tone::Warning, "candidate"),
        _ => (Tone::Observation, "observation"),
    };
    let capability = sources.capability;
    let title = capability_label(capability);
    match name {
        Some(name) => out.diagnostic(
            tone,
            label,
            capability.id(),
            format_args!("{title} · {}", safe_text(name)),
        ),
        None => out.diagnostic(tone, label, capability.id(), format_args!("{title}")),
    }
}

pub(super) fn render_action_counts(
    out: &mut Text<'_>,
    findings: usize,
    summary: Option<&PackageSummary>,
) -> io::Result<()> {
    let mut counts = format!(
        "{findings} security {}",
        plural(findings, "finding", "findings")
    );
    if let Some(summary) = summary {
        use std::fmt::Write as _;

        let count = summary.observed_pairs();
        let _ = write!(
            counts,
            " · {count} code {} to review",
            plural(count, "capability", "capabilities")
        );
        let ambiguous = summary.ambiguous_pairs();
        if ambiguous > 0 {
            let _ = write!(
                counts,
                " · {ambiguous} ambiguous {}",
                plural(ambiguous, "candidate", "candidates")
            );
        }
    }
    out.line("  ", &counts)
}

pub(super) fn render_sources(
    out: &mut Text<'_>,
    sources: &CapabilitySources<'_>,
) -> io::Result<()> {
    let kind = match sources.code_match() {
        CodeMatch::Ambiguous => "Candidate",
        _ => "Code",
    };
    for location in sources.code_locations() {
        reference(out, kind, &safe_text(location.path), location.lines)?;
    }
    match sources.text {
        TextEvidence::Unknown(_) => writeln!(out, "    Instructions  Unknown")?,
        TextEvidence::Absent => writeln!(
            out,
            "    Instructions  No matching direct instruction detected"
        )?,
        TextEvidence::ExampleOnly(example) => {
            writeln!(out, "    Instructions  Only example evidence recognized")?;
            reference(out, "Example", "SKILL.md", example)?;
        }
        TextEvidence::Direct(instruction) => {
            reference(out, "Instructions", "SKILL.md", instruction)?
        }
        TextEvidence::DirectAndExample {
            instruction,
            example,
        } => {
            reference(out, "Instructions", "SKILL.md", instruction)?;
            reference(out, "Example", "SKILL.md", example)?;
        }
    }
    let message = match sources.code_match() {
        CodeMatch::Observed => return Ok(()),
        CodeMatch::Ambiguous => {
            "Code          Ambiguous · A tracked name may have been reassigned before this call"
        }
        CodeMatch::Absent => {
            "No matching operation recognized in the inspected scripts. Other implementations remain possible."
        }
        CodeMatch::NoSupportedScripts => "Code          No supported scripts inspected",
        CodeMatch::Unknown if sources.code_coverage == CodeCoverage::Limited => {
            "Code          Unknown · Possible code was not analyzed"
        }
        CodeMatch::Unknown => "Code          Unknown · package inspection incomplete",
    };
    wrapped(out, "    ", message)
}

pub(super) fn capability_check(capability: Capability) -> &'static str {
    match capability {
        Capability::NetworkAccess => "Check whether this Skill needs a network request.",
        Capability::ProgramExecution => "Check which program the Skill needs to run.",
        Capability::FileWrites => "Check which file writes the Skill needs.",
        Capability::DependencyInstallation => {
            "Check which dependency installations the Skill needs."
        }
        Capability::CredentialReferences => "Check why the Skill needs a credential reference.",
    }
}

pub(super) fn reference(
    out: &mut Text<'_>,
    kind: &str,
    path: &str,
    lines: Lines,
) -> io::Result<()> {
    let additional = lines.additional;
    let suffix = if additional == 0 {
        String::new()
    } else {
        format!(
            " · +{additional} matching {}",
            plural(additional, "line", "lines")
        )
    };
    wrapped(
        out,
        "    ",
        &format!("{kind:<12}  {path}:{}{suffix}", lines.first),
    )
}

pub(super) fn render_coverage(
    out: &mut Text<'_>,
    inventory: &Inventory,
    packages: &PackageReview,
    verbose: bool,
) -> io::Result<()> {
    let summary = packages.summary();
    if verbose {
        writeln!(out, "    {:<26}{}", "Scripts inspected", summary.inspected)?;
    }
    render_coverage_counts(out, summary)?;

    for entry in packages.packages() {
        let path = || skill_path(inventory, entry.skill());
        match entry.files() {
            PackageFiles::Absent if verbose => {
                wrapped(out, "    ", &path())?;
                writeln!(out, "      No scripts directory")?;
            }
            PackageFiles::ManifestUnavailable => {
                wrapped(out, "    ", &path())?;
                writeln!(
                    out,
                    "      Scripts skipped because the manifest was unavailable"
                )?;
            }
            PackageFiles::Skipped(issue) => {
                wrapped(out, "    ", &path())?;
                writeln!(out, "      scripts/ · {issue}")?;
            }
            PackageFiles::Listed(files) => {
                let mut header = false;
                for file in files {
                    if !verbose
                        && file.outcome.problem().is_none()
                        && !file.outcome.limits_code_coverage()
                    {
                        continue;
                    }
                    if !header {
                        wrapped(out, "    ", &path())?;
                        header = true;
                    }
                    render_script(out, "      ", file)?;
                }
                if files.is_empty() && verbose {
                    wrapped(out, "    ", &path())?;
                    writeln!(out, "      Empty scripts directory")?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn render_script(out: &mut Text<'_>, indent: &str, file: &Script) -> io::Result<()> {
    let description = match &file.outcome {
        ScriptOutcome::Skipped(issue) => issue.to_string(),
        ScriptOutcome::Inspected(result) => match result.problem {
            Some(issue) => format!("Partially inspected · {issue}"),
            None => "Inspected".into(),
        },
        ScriptOutcome::Unsupported => "Unsupported extension".into(),
        ScriptOutcome::UnanalyzedCode => "Possible code · No analyzer for this file type".into(),
        ScriptOutcome::Nested => "Nested directory outside this scan".into(),
    };
    let detail = match file.relative_path() {
        Some(path) => format!("{} · {description}", safe_text(path)),
        None => format!("scripts/ · {description}"),
    };
    wrapped(out, indent, &detail)
}

/// Names shown before a default report refers to `--verbose`.
const OUTSIDE_PREVIEW: usize = 20;

pub(super) fn render_outside(
    out: &mut Text<'_>,
    outside: &OutsideCode,
    verbose: bool,
) -> io::Result<()> {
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
