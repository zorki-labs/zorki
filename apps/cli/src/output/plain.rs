use std::io::{self, Write};

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) mod environment;
pub(crate) mod explain;
mod inspect;
pub(crate) use inspect::render_inspect;
mod inventory;
mod package_review;
pub(crate) use inventory::{render_inventory, render_summary};
mod review;
pub(crate) use review::render_review;

use crate::discovery::LocalSource;
use crate::evidence::terminal_key;

use zorki_core::mcp::{
    ChangeKind, Format, Report, Server, ServerChanges, Setting, Snapshot, SourceRole, ToolRule,
    Transport, Warning,
};

pub(crate) fn render(out: &mut impl Write, report: &Report, demo: bool) -> io::Result<()> {
    let current = report.after();
    let before = report.before();
    let mode = if demo {
        "built-in demo"
    } else if before.is_some() {
        "configuration diff"
    } else {
        "configuration scan"
    };
    writeln!(out, "ZORKI | {mode}\n\nSources")?;
    for snapshot in before.into_iter().chain([current]) {
        let section = snapshot.format.server_section();
        let coverage = if snapshot.has_server_section {
            ""
        } else {
            " absent"
        };
        writeln!(
            out,
            "  {} {:?} | {} {section}{coverage} ({} servers)",
            role(snapshot.role),
            snapshot.label,
            snapshot.format.assistant(),
            snapshot.servers.len()
        )?;
    }

    writeln!(out, "\n{}", current.format.assistant())?;
    if current.servers.is_empty() {
        writeln!(
            out,
            "  No MCP servers declared in the selected current source."
        )?;
    }
    render_servers(out, current, before)?;

    if let Some(before) = before {
        writeln!(out, "\nChanges ({})", report.change_count())?;
        if report.changes().is_empty() {
            writeln!(out, "  No changes in the supported settings.")?;
        }
        for group in report.changes() {
            render_changes(out, before, current, group)?;
        }
    }

    for snapshot in before.into_iter().chain([current]) {
        if snapshot.warnings.is_empty() {
            continue;
        }
        writeln!(
            out,
            "\nCoverage warnings for {} {:?}",
            role(snapshot.role),
            snapshot.label
        )?;
        render_warnings(out, snapshot)?;
    }

    writeln!(
        out,
        "\nScope: declared settings from one layer per file. Tool availability, account permissions, and tool calls remain unverified."
    )?;
    if before.is_some() && !report.changes().is_empty() {
        writeln!(
            out,
            "What to check: confirm the change was intentional in the cited settings."
        )?;
    }
    if demo {
        writeln!(
            out,
            "\nUse your own files\n  zorki scan ./config.toml --cli\n  zorki diff ./before.toml ./after.toml --cli"
        )?;
    }
    Ok(())
}

fn render_warnings(out: &mut impl Write, snapshot: &Snapshot) -> io::Result<()> {
    for warning in &snapshot.warnings {
        match warning {
            Warning::OtherTopLevelSettings => {
                writeln!(
                    out,
                    "  Settings outside {} were skipped.",
                    snapshot.format.server_section()
                )?;
            }
            Warning::OtherServerSettings(name) => {
                writeln!(
                    out,
                    "  {} has settings outside the supported fields.",
                    terminal_key(snapshot.format, name)
                )?;
            }
            Warning::MissingTransport(name) => {
                writeln!(
                    out,
                    "  {} declares neither command nor url.",
                    terminal_key(snapshot.format, name)
                )?;
            }
            Warning::AmbiguousTransport(name) => {
                writeln!(
                    out,
                    "  {} declares both command and url.",
                    terminal_key(snapshot.format, name)
                )?;
            }
            Warning::UnknownTransport(name) => {
                writeln!(
                    out,
                    "  {} has an unknown or inconsistent transport declaration.",
                    terminal_key(snapshot.format, name)
                )?;
            }
            _ => writeln!(out, "  Some settings could not be analyzed.")?,
        }
    }
    Ok(())
}

pub(crate) fn render_local(out: &mut impl Write, sources: &[LocalSource]) -> io::Result<()> {
    writeln!(out, "ZORKI | local discovery")?;
    for source in sources {
        writeln!(out, "\n{} | {}", source.format.assistant(), source.location)?;
        match &source.result {
            Ok(report) => {
                let snapshot = report.after();
                let section = source.format.server_section();
                if !snapshot.has_server_section {
                    writeln!(out, "  Section {section} absent")?;
                } else if snapshot.servers.is_empty() {
                    writeln!(out, "  Section {section} is empty")?;
                } else {
                    render_servers(out, snapshot, None)?;
                }
                render_warnings(out, snapshot)?;
            }
            Err(error) => writeln!(out, "  {error}")?,
        }
    }
    writeln!(
        out,
        "\nScope: user-level declarations. Project settings, profiles, plugins, Skills, and organization settings are outside this report."
    )?;
    writeln!(
        out,
        "Discovery does not verify installed assistants, active servers, available tools, or account permissions."
    )?;
    if sources.iter().all(|source| {
        source
            .result
            .as_ref()
            .map_or(true, |report| report.after().servers.is_empty())
    }) {
        writeln!(
            out,
            "\nInspect a file or open the synthetic demo\n  zorki scan ./config.toml --cli\n  zorki demo --cli"
        )?;
    }
    Ok(())
}

fn render_servers(
    out: &mut impl Write,
    current: &Snapshot,
    before: Option<&Snapshot>,
) -> io::Result<()> {
    for (name, server) in &current.servers {
        let allow = if server.has_allow_list {
            "explicit allow list"
        } else if current.format.supports_tool_rules() {
            "no explicit allow list"
        } else {
            "no explicit tool list"
        };
        let server_path = terminal_key(current.format, name);
        write!(
            out,
            "  {server_path} [{}, {}, {allow}]",
            enabled_label(server),
            transport_label(server.transport),
        )?;
        if server.enabled.is_some() {
            write!(out, " / enabled")?;
        }
        for setting in server.transport.settings() {
            if let Some(key) = setting.key(current.format) {
                write!(out, " / {key}")?;
            }
        }
        writeln!(out)?;
        let old_server = before.and_then(|snapshot| snapshot.servers.get(name));
        for (tool, rule) in &server.tools {
            let marker = match old_server {
                Some(old) if !old.tools.contains_key(tool) => "+ ",
                Some(old) if old.tools.get(tool) != Some(rule) => "~ ",
                _ => "",
            };
            let list_keys = match rule {
                ToolRule::Listed => "enabled_tools",
                ToolRule::Excluded => "disabled_tools",
                ToolRule::ListedAndExcluded => "enabled_tools / disabled_tools",
            };
            writeln!(
                out,
                "    {marker}{tool:?} [{}] | {list_keys}",
                rule_label(Some(*rule))
            )?;
        }
    }
    Ok(())
}

fn render_changes(
    out: &mut impl Write,
    before: &Snapshot,
    after: &Snapshot,
    group: &ServerChanges,
) -> io::Result<()> {
    let name = &group.server;
    let format = after.format;
    let key = terminal_key(format, name);
    let old = before.servers.get(name);
    let new = after.servers.get(name);
    let mut show_allow = false;
    let mut show_deny = false;
    writeln!(out, "  {key}")?;
    for kind in &group.kinds {
        match kind {
            ChangeKind::ServerAdded | ChangeKind::ServerRemoved => {
                let description = if new.is_some() {
                    "+ server added"
                } else {
                    "- server removed"
                };
                writeln!(out, "    {description}")?;
                for (source, server) in [(before, old), (after, new)] {
                    source_prefix(out, source, &key)?;
                    if let Some(server) = server {
                        writeln!(
                            out,
                            "[{}, {}]",
                            enabled_label(server),
                            transport_label(server.transport)
                        )?;
                    } else {
                        writeln!(out, "(absent)")?;
                    }
                }
                show_allow = format.supports_tool_rules();
                show_deny = format.supports_tool_rules();
            }
            ChangeKind::ServerEnabled | ChangeKind::ServerDisabled => {
                let description = if *kind == ChangeKind::ServerEnabled {
                    "~ server enabled"
                } else {
                    "~ server disabled"
                };
                writeln!(out, "    {description}")?;
                let key = setting_key(format, &key, Setting::Enabled);
                for (source, server) in [(before, old), (after, new)] {
                    source_prefix(out, source, &key)?;
                    match server.and_then(|server| server.enabled) {
                        Some(value) => writeln!(out, "= {value}")?,
                        None => writeln!(out, "(omitted, defaults to true)")?,
                    }
                }
            }
            ChangeKind::TransportChanged => {
                writeln!(out, "    ~ transport category changed")?;
                for (source, server) in [(before, old), (after, new)] {
                    if let Some(server) = server {
                        source_prefix(out, source, &key)?;
                        write!(out, "{}", transport_label(server.transport))?;
                        for setting in server.transport.category_settings(format) {
                            write!(out, " ({})", setting_key(format, &key, *setting))?;
                        }
                        writeln!(out)?;
                    }
                }
            }
            ChangeKind::AllowListChanged => {
                if new.is_some_and(|server| server.has_allow_list) {
                    writeln!(out, "    + explicit allow list declared")?;
                } else {
                    writeln!(
                        out,
                        "    - explicit allow list removed; available tools remain unknown"
                    )?;
                }
                show_allow = true;
            }
            ChangeKind::ToolRuleChanged(tool) => {
                let prior = old.and_then(|server| server.tools.get(tool)).copied();
                let next = new.and_then(|server| server.tools.get(tool)).copied();
                let (marker, description) = match (prior, next) {
                    (None, Some(ToolRule::Listed)) => ("+", "added to the allow list"),
                    (None, _) => ("+", rule_label(next)),
                    (_, None) => ("-", "explicit rule removed"),
                    _ => ("~", rule_label(next)),
                };
                writeln!(
                    out,
                    "    {marker} {tool:?} | {description} (before: {})",
                    rule_label(prior)
                )?;
                show_allow |=
                    prior.is_some_and(ToolRule::is_listed) || next.is_some_and(ToolRule::is_listed);
                show_deny |= prior.is_some_and(ToolRule::is_excluded)
                    || next.is_some_and(ToolRule::is_excluded);
            }
            _ => writeln!(out, "    ~ supported setting changed")?,
        }
    }
    for (setting, show) in [
        (Setting::EnabledTools, show_allow),
        (Setting::DisabledTools, show_deny),
    ] {
        if show {
            let setting_path = setting_key(format, &key, setting);
            for (source, server) in [(before, old), (after, new)] {
                source_prefix(out, source, &setting_path)?;
                write_list(out, server, setting)?;
            }
        }
    }
    Ok(())
}

fn source_prefix(out: &mut impl Write, source: &Snapshot, key: &str) -> io::Result<()> {
    write!(
        out,
        "      {} {:?} | {key} ",
        role(source.role),
        source.label
    )
}

fn write_list(out: &mut impl Write, server: Option<&Server>, setting: Setting) -> io::Result<()> {
    let Some(server) = server else {
        return writeln!(out, "(server absent)");
    };
    let allow = setting == Setting::EnabledTools;
    if (allow && !server.has_allow_list) || (!allow && !server.has_deny_list) {
        return writeln!(out, "(omitted)");
    }
    let mut tools = server.tools.iter().filter(|(_, rule)| {
        if allow {
            rule.is_listed()
        } else {
            rule.is_excluded()
        }
    });
    write!(out, "= [")?;
    if let Some((first, _)) = tools.next() {
        write!(out, "{first:?}")?;
        for (tool, _) in tools {
            write!(out, ", {tool:?}")?;
        }
    }
    writeln!(out, "]")
}

fn setting_key(format: Format, server: &str, setting: Setting) -> String {
    match setting.key(format) {
        Some(key) => format!("{server}.{key}"),
        None => server.to_owned(),
    }
}

fn rule_label(rule: Option<ToolRule>) -> &'static str {
    match rule {
        Some(ToolRule::Listed) => "allow-listed",
        Some(ToolRule::Excluded) => "excluded by deny list",
        Some(ToolRule::ListedAndExcluded) => "allow-listed and excluded by deny list",
        None => "no explicit rule",
    }
}

fn transport_label(transport: Transport) -> &'static str {
    match transport {
        Transport::Stdio => "stdio",
        Transport::StreamableHttp => "streamable HTTP",
        Transport::Remote => "remote (protocol unspecified)",
        Transport::Sse => "SSE",
        Transport::WebSocket => "WebSocket",
        Transport::Unspecified => "transport unspecified",
        Transport::Ambiguous => "ambiguous transport",
    }
}

fn enabled_label(server: &Server) -> &'static str {
    match server.enabled {
        Some(true) => "enabled",
        Some(false) => "disabled",
        None if server.default_enabled == Some(true) => "enabled by default",
        None => "enablement unknown",
    }
}

fn role(role: SourceRole) -> &'static str {
    match role {
        SourceRole::Current => "Current",
        SourceRole::Before => "Before",
        SourceRole::After => "After",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evidence_paths_quote_dots_and_escape_control_characters() {
        let format = Format::CodexToml;
        assert_eq!(terminal_key(format, "docs.v2"), "mcp_servers.\"docs.v2\"");
        assert_eq!(
            terminal_key(format, "a\u{1b}\nb"),
            "mcp_servers.\"a\\u{1b}\\nb\""
        );
        assert_eq!(terminal_key(format, ""), "mcp_servers.\"\"");
    }
}
