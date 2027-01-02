use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::base::{Format, bounded};

/// Borrowed configuration bytes and their display label.
///
/// The bytes are intentionally omitted from debug and error interfaces.
pub struct Source<'a> {
    pub(crate) format: Format,
    pub(crate) label: &'a str,
    pub(crate) bytes: &'a [u8],
}

impl<'a> Source<'a> {
    /// Create an input. Use a short label such as a basename and keep secrets
    /// out of it. Labels are limited to 255 bytes at a UTF-8 boundary.
    pub fn new(format: Format, label: &'a str, bytes: &'a [u8]) -> Self {
        Self {
            format,
            label: &label[..label.floor_char_boundary(255)],
            bytes,
        }
    }
}

/// Identifies a snapshot even when labels are identical.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceRole {
    /// The single source in a scan.
    Current,
    /// The baseline of a comparison.
    Before,
    /// The current source in a comparison.
    After,
}

/// Normalized snapshots and their declared changes.
///
/// ```compile_fail,E0616
/// use zorki_core::mcp::Report;
///
/// fn clear_changes(report: &mut Report) {
///     report.changes.clear();
/// }
/// ```
#[derive(Debug, Eq, PartialEq)]
pub struct Report {
    before: Option<Snapshot>,
    after: Snapshot,
    changes: Vec<ServerChanges>,
}

impl Report {
    pub(crate) fn new(
        before: Option<Snapshot>,
        after: Snapshot,
        changes: Vec<ServerChanges>,
    ) -> Self {
        Self {
            before,
            after,
            changes,
        }
    }

    /// The comparison baseline, when present.
    pub fn before(&self) -> Option<&Snapshot> {
        self.before.as_ref()
    }

    /// Consume the report and return its current snapshot.
    pub fn into_after(self) -> Snapshot {
        self.after
    }

    /// The current snapshot for a scan or comparison.
    pub fn after(&self) -> &Snapshot {
        &self.after
    }

    /// Nonempty change groups ordered by server name.
    pub fn changes(&self) -> &[ServerChanges] {
        &self.changes
    }

    /// The total number of declaration changes across all servers.
    pub fn change_count(&self) -> usize {
        self.changes.iter().map(|group| group.kinds.len()).sum()
    }
}

/// The declared graph and coverage for one selected configuration.
#[derive(Debug, Eq, PartialEq)]
pub struct Snapshot {
    /// The analysis format and associated assistant.
    pub format: Format,
    /// The snapshot's role in this report.
    pub role: SourceRole,
    /// The caller-provided display label.
    pub label: String,
    /// Whether the supported server section was present.
    pub has_server_section: bool,
    /// Declared server edges from the assistant, keyed by server name.
    pub servers: BTreeMap<String, Server>,
    /// Coverage and transport warnings.
    pub warnings: Vec<Warning>,
}

/// Settings for one declared MCP server.
#[derive(Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Server {
    /// An explicit enabled setting. Absence leaves the format default in effect.
    pub enabled: Option<bool>,
    /// Enablement documented by the format when the setting is omitted.
    pub default_enabled: Option<bool>,
    /// The declared transport category.
    pub transport: Transport,
    /// Whether an explicit allow list exists, including an empty list.
    pub has_allow_list: bool,
    /// Whether a deny list was written, including an empty list.
    pub has_deny_list: bool,
    /// Declared tool filter edges, keyed by tool name.
    #[serde(deserialize_with = "bounded::map::<_, _, _, 65536>")]
    pub tools: BTreeMap<String, ToolRule>,
}

impl Server {
    /// Whether the declaration or its supported default enables this server.
    pub fn is_enabled(&self) -> bool {
        self.declared_enabled() == Some(true)
    }

    /// Enablement from the declaration and its format. `None` means unknown.
    pub fn declared_enabled(&self) -> Option<bool> {
        self.enabled.or(self.default_enabled)
    }
}

/// Transport categories obtained from declared connection keys.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub enum Transport {
    /// A launcher command is declared.
    Stdio,
    /// A streamable HTTP URL is declared.
    StreamableHttp,
    /// A remote connection whose precise protocol is unspecified.
    Remote,
    /// A remote endpoint declares Server-Sent Events.
    Sse,
    /// A remote endpoint declares WebSocket.
    WebSocket,
    /// A supported transport cannot be determined from the declaration.
    Unspecified,
    /// Both connection settings are declared.
    Ambiguous,
}

impl Transport {
    /// Source settings that contributed to this category.
    pub fn settings(self) -> &'static [Setting] {
        match self {
            Self::Stdio => &[Setting::Command],
            Self::StreamableHttp | Self::Remote | Self::Sse | Self::WebSocket => &[Setting::Url],
            Self::Unspecified => &[],
            Self::Ambiguous => &[Setting::Command, Setting::Url],
        }
    }

    /// Settings to cite for the classified transport in this format.
    pub fn category_settings(self, format: Format) -> &'static [Setting] {
        match (format, self) {
            (Format::ClaudeCodeJson, Self::StreamableHttp | Self::Sse | Self::WebSocket) => {
                &[Setting::TransportType]
            }
            _ => self.settings(),
        }
    }
}

/// Membership in the declared tool filters. Exclusion takes precedence.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub enum ToolRule {
    /// Listed in the allow list only.
    Listed,
    /// Listed in the deny list only.
    Excluded,
    /// Listed in both lists and excluded by the filter.
    ListedAndExcluded,
}

impl ToolRule {
    /// Whether the tool appears in the allow list.
    pub fn is_listed(self) -> bool {
        matches!(self, Self::Listed | Self::ListedAndExcluded)
    }

    /// Whether the tool is excluded by a deny-list entry.
    pub fn is_excluded(self) -> bool {
        matches!(self, Self::Excluded | Self::ListedAndExcluded)
    }
}

/// A known source key or table. Combine with an optional server name and a
/// snapshot's role and label to locate evidence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Setting {
    /// The supported root section.
    McpServers,
    /// The JSON document root.
    JsonRoot,
    /// The supported root object of JSON MCP servers.
    JsonMcpServers,
    /// An individual MCP server object in JSON.
    JsonServer,
    /// An individual server table.
    Server,
    /// The stdio connection key.
    Command,
    /// The streamable HTTP connection key.
    Url,
    /// The explicit JSON transport discriminator.
    TransportType,
    /// The server enablement key.
    Enabled,
    /// The tool allow-list key.
    EnabledTools,
    /// The tool deny-list key.
    DisabledTools,
}

impl Setting {
    /// The literal key for this setting in a supported format.
    pub fn key(self, format: Format) -> Option<&'static str> {
        match format {
            Format::CodexToml => self.codex_key(),
            Format::CursorJson | Format::ClaudeCodeJson => match self {
                Self::JsonMcpServers => Some("mcpServers"),
                Self::Command => Some("command"),
                Self::Url => Some("url"),
                Self::TransportType if format == Format::ClaudeCodeJson => Some("type"),
                _ => None,
            },
        }
    }

    /// The literal Codex key, when it is a fixed segment.
    pub fn codex_key(self) -> Option<&'static str> {
        match self {
            Self::McpServers => Some("mcp_servers"),
            Self::Server
            | Self::JsonRoot
            | Self::JsonMcpServers
            | Self::JsonServer
            | Self::TransportType => None,
            Self::Command => Some("command"),
            Self::Url => Some("url"),
            Self::Enabled => Some("enabled"),
            Self::EnabledTools => Some("enabled_tools"),
            Self::DisabledTools => Some("disabled_tools"),
        }
    }
}

/// Coverage warning scoped to the source or a specific server.
#[derive(Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Warning {
    /// Settings outside the supported root section were ignored.
    OtherTopLevelSettings,
    /// The named server has additional settings outside the projection.
    OtherServerSettings(String),
    /// The named server does not declare either supported connection key.
    MissingTransport(String),
    /// The named server declares both supported connection keys.
    AmbiguousTransport(String),
    /// The named server uses an unknown or inconsistent transport declaration.
    UnknownTransport(String),
}

/// A server's changes. Look up both sides in the report's snapshots for evidence.
#[derive(Debug, Eq, PartialEq)]
pub struct ServerChanges {
    /// The server affected by these changes.
    pub server: String,
    /// Server settings followed by tool rule changes ordered by tool name.
    pub kinds: Vec<ChangeKind>,
}

/// The change types produced by comparing two normalized snapshots.
#[derive(Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ChangeKind {
    /// A server was added to the configuration.
    ServerAdded,
    /// A server was removed from the configuration.
    ServerRemoved,
    /// The server became enabled in the selected layer.
    ServerEnabled,
    /// The server became disabled in the selected layer.
    ServerDisabled,
    /// The transport category changed.
    TransportChanged,
    /// An explicit allow list appeared or disappeared.
    AllowListChanged,
    /// Membership changed in at least one of the known lists for this tool.
    ToolRuleChanged(String),
}
