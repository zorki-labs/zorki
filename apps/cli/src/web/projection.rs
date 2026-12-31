use std::collections::{BTreeMap, BTreeSet};

use zorki_core::mcp::{ChangeKind, Format, Report, Server, Snapshot, ToolRule, Transport, Warning};

use super::wire;
use crate::discovery::{LocalError, LocalSource, configuration_formats};
use crate::{Run, evidence::lookup_key};

pub(super) fn initial(run: &Run) -> wire::Review {
    match run {
        Run::Selected { report, demo } => project(report, *demo),
        Run::Local(sources) => local(sources),
    }
}

pub(super) fn local(sources: &[LocalSource]) -> wire::Review {
    wire::Review {
        discovery: Some(wire::LocalDiscovery {
            sources: sources.iter().map(local_source).collect(),
        }),
        formats: formats(),
        ..Default::default()
    }
}

fn local_source(candidate: &LocalSource) -> wire::LocalSource {
    use wire::SourceStatus;

    let mut result = wire::LocalSource {
        assistant: candidate.format.assistant().into(),
        location: candidate.location.into(),
        section: candidate.format.server_section().into(),
        ..Default::default()
    };
    result.status = match &candidate.result {
        Ok(report) => {
            let projected = project_report(report, false);
            result.source = projected.current;
            result.servers = projected.servers;
            if !report.after().has_server_section {
                SourceStatus::MissingSection
            } else if result.servers.is_empty() {
                SourceStatus::EmptySection
            } else {
                SourceStatus::Available
            }
        }
        Err(error) => {
            result.diagnostic = error.to_string();
            match error {
                LocalError::Missing => SourceStatus::FileNotFound,
                LocalError::LocationUnavailable => SourceStatus::LocationUnavailable,
                LocalError::UnsafePath => SourceStatus::UnsafePath,
                LocalError::Read => SourceStatus::ReadError,
                LocalError::TooLarge => SourceStatus::TooLarge,
                LocalError::Invalid(_) => SourceStatus::InvalidConfiguration,
            }
        }
    }
    .into();
    result
}

pub(super) fn project(report: &Report, demo: bool) -> wire::Review {
    let mut review = project_report(report, demo);
    review.formats = formats();
    review
}

fn formats() -> Vec<wire::ConfigurationFormat> {
    configuration_formats()
        .map(|(id, format)| wire::ConfigurationFormat {
            id: id.into(),
            assistant: format.assistant().into(),
        })
        .collect()
}

fn project_report(report: &Report, demo: bool) -> wire::Review {
    let current = report.after();
    let before = report.before();
    let before_servers = before
        .into_iter()
        .flat_map(|snapshot| snapshot.servers.keys());
    let names: BTreeSet<_> = current.servers.keys().chain(before_servers).collect();
    let current_warnings = server_warnings(current);
    let before_warnings = before.map(server_warnings).unwrap_or_default();
    let mut groups = report.changes().iter().peekable();
    let mut changes = Vec::new();
    let mut servers = Vec::with_capacity(names.len());

    for (server_index, name) in names.into_iter().enumerate() {
        let kinds = groups.next_if(|group| &group.server == name);
        let old = before.and_then(|snapshot| snapshot.servers.get(name));
        let new = current.servers.get(name);
        let changed_tools: BTreeSet<_> = kinds
            .into_iter()
            .flat_map(|group| &group.kinds)
            .filter_map(|kind| match kind {
                ChangeKind::ToolRuleChanged(tool) => Some(tool.as_str()),
                _ => None,
            })
            .collect();
        let tools: BTreeSet<_> = old
            .into_iter()
            .chain(new)
            .flat_map(|server| server.tools.keys())
            .collect();
        let tool_indices: BTreeMap<_, _> = tools
            .iter()
            .enumerate()
            .map(|(index, tool)| (tool.as_str(), index as u32))
            .collect();

        let tools = tools
            .into_iter()
            .map(|tool| {
                let from = old.and_then(|server| server.tools.get(tool)).copied();
                let to = new.and_then(|server| server.tools.get(tool)).copied();
                let changed = changed_tools.contains(tool.as_str());
                wire::Tool {
                    name: tool.clone(),
                    before: from.map(rule),
                    current: to.map(rule),
                    allow_delta: membership(changed, from, to, ToolRule::is_listed).into(),
                    deny_delta: membership(changed, from, to, ToolRule::is_excluded).into(),
                }
            })
            .collect();

        if let Some(group) = kinds {
            for kind in &group.kinds {
                let (kind, tool_index) = match kind {
                    ChangeKind::ServerAdded => (wire::ChangeKind::ServerAdded, None),
                    ChangeKind::ServerRemoved => (wire::ChangeKind::ServerRemoved, None),
                    ChangeKind::ServerEnabled => (wire::ChangeKind::ServerEnabled, None),
                    ChangeKind::ServerDisabled => (wire::ChangeKind::ServerDisabled, None),
                    ChangeKind::TransportChanged => (wire::ChangeKind::TransportChanged, None),
                    ChangeKind::AllowListChanged => (wire::ChangeKind::AllowListChanged, None),
                    ChangeKind::ToolRuleChanged(tool) => (
                        wire::ChangeKind::ToolRuleChanged,
                        tool_indices.get(tool.as_str()).copied(),
                    ),
                    _ => (wire::ChangeKind::Unspecified, None),
                };
                changes.push(wire::Change {
                    server_index: server_index as u32,
                    kind: kind.into(),
                    tool_index,
                });
            }
        }
        servers.push(wire::Server {
            name: name.clone(),
            setting_key: lookup_key(current.format, name),
            before: old.map(|server| {
                side(
                    current.format,
                    server,
                    before_warnings.contains(name.as_str()),
                )
            }),
            current: new.map(|server| {
                side(
                    current.format,
                    server,
                    current_warnings.contains(name.as_str()),
                )
            }),
            tools,
        });
    }

    wire::Review {
        current: Some(source(current)),
        before: before.map(source),
        demo,
        servers,
        changes,
        discovery: None,
        formats: Vec::new(),
    }
}

fn source(snapshot: &Snapshot) -> wire::Source {
    wire::Source {
        filename: snapshot.label.clone(),
        server_count: snapshot.servers.len() as u32,
        rule_count: snapshot
            .servers
            .values()
            .map(|server| server.tools.len() as u32)
            .sum(),
        has_server_section: snapshot.has_server_section,
        other_top_level_settings: snapshot.warnings.contains(&Warning::OtherTopLevelSettings),
        assistant: snapshot.format.assistant().into(),
        section: snapshot.format.server_section().into(),
        supports_tool_rules: snapshot.format.supports_tool_rules(),
    }
}

fn server_warnings(snapshot: &Snapshot) -> BTreeSet<&str> {
    snapshot
        .warnings
        .iter()
        .filter_map(|warning| match warning {
            Warning::OtherServerSettings(name) => Some(name.as_str()),
            _ => None,
        })
        .collect()
}

fn side(format: Format, server: &Server, other_server_settings: bool) -> wire::ServerSide {
    let transport = match server.transport {
        Transport::Stdio => wire::Transport::Stdio,
        Transport::StreamableHttp => wire::Transport::StreamableHttp,
        Transport::Remote => wire::Transport::Remote,
        Transport::Sse => wire::Transport::Sse,
        Transport::WebSocket => wire::Transport::WebSocket,
        Transport::Unspecified => wire::Transport::Unspecified,
        Transport::Ambiguous => wire::Transport::Ambiguous,
    };
    wire::ServerSide {
        enabled: server.enabled,
        transport: transport.into(),
        has_allow_list: server.has_allow_list,
        has_deny_list: server.has_deny_list,
        other_server_settings,
        default_enabled: server.default_enabled,
        transport_keys: server
            .transport
            .category_settings(format)
            .iter()
            .filter_map(|setting| setting.key(format).map(str::to_owned))
            .collect(),
    }
}

fn rule(rule: ToolRule) -> wire::Rule {
    wire::Rule {
        listed: rule.is_listed(),
        excluded: rule.is_excluded(),
    }
}

fn membership(
    changed: bool,
    before: Option<ToolRule>,
    current: Option<ToolRule>,
    includes: impl Fn(ToolRule) -> bool,
) -> wire::MembershipDelta {
    if !changed {
        return wire::MembershipDelta::Unchanged;
    }
    match (before.is_some_and(&includes), current.is_some_and(includes)) {
        (false, true) => wire::MembershipDelta::Added,
        (true, false) => wire::MembershipDelta::Removed,
        _ => wire::MembershipDelta::Unchanged,
    }
}
