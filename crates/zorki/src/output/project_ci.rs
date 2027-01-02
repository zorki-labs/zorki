use std::io::{self, Write};
use std::process::ExitCode;

use crate::discovery::project::{ProjectResult, ProjectSummary};

use super::capability_label;

const TITLE: &str = "Zorki · Project check";

pub(crate) fn render(out: &mut impl Write, summary: &ProjectSummary) -> io::Result<ExitCode> {
    writeln!(out, "{TITLE}")?;
    for (label, count) in [
        ("Skills selected", summary.skills),
        ("Instruction files reviewed", summary.reviewed),
        ("Scripts inspected", summary.scripts_inspected),
        ("Security findings", summary.findings),
        ("Capability observations", summary.capabilities.observed),
    ] {
        row(out, label, count)?;
    }
    for (category, count) in summary.capabilities.categories() {
        writeln!(
            out,
            "    {} {:<24} {count}",
            category.id(),
            capability_label(category),
        )?;
    }
    for (label, count) in [
        ("Instruction evidence", summary.capabilities.text),
        ("Code evidence", summary.capabilities.code),
        ("Ambiguous candidates", summary.capabilities.ambiguous),
        ("MCP declarations", summary.mcp.declarations),
        ("MCP configuration files parsed", summary.mcp.parsed),
        ("Coverage gaps", summary.gaps.total()),
    ] {
        row(out, label, count)?;
    }
    for (reason, count) in summary.gaps.reasons() {
        writeln!(out, "    {reason:<32} {count}")?;
    }
    if summary.script_directories_unavailable != 0 {
        row(
            out,
            "Unavailable script directories",
            summary.script_directories_unavailable,
        )?;
    }
    let (label, status) = match summary.result() {
        ProjectResult::Empty => ("Empty", ExitCode::SUCCESS),
        ProjectResult::Complete => ("Complete", ExitCode::SUCCESS),
        ProjectResult::Limited => ("Limited", ExitCode::SUCCESS),
        ProjectResult::Partial => ("Partial", ExitCode::from(42)),
    };
    row(out, "Result", label)?;
    Ok(status)
}

pub(crate) fn render_failed(out: &mut impl Write) -> io::Result<ExitCode> {
    writeln!(out, "{TITLE}")?;
    row(out, "Result", "Failed")?;
    Ok(ExitCode::FAILURE)
}

fn row(out: &mut impl Write, label: &str, value: impl std::fmt::Display) -> io::Result<()> {
    writeln!(out, "  {label:<34} {value}")
}
