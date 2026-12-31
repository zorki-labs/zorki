use serde::{Deserialize, Serialize};

/// Supported input formats and their associated assistant.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, Ord, PartialOrd)]
#[non_exhaustive]
pub enum Format {
    /// Explicit MCP server settings from a Codex TOML file.
    CodexToml,
    /// Top-level MCP server settings from Cursor's user JSON.
    CursorJson,
    /// Top-level MCP server settings from Claude Code's user JSON.
    ClaudeCodeJson,
}

impl Format {
    /// The assistant whose configuration this format describes.
    pub fn assistant(self) -> &'static str {
        match self {
            Self::CodexToml => "Codex",
            Self::CursorJson => "Cursor",
            Self::ClaudeCodeJson => "Claude Code",
        }
    }

    /// The supported root section for server declarations.
    pub fn server_section(self) -> &'static str {
        match self {
            Self::CodexToml => "mcp_servers",
            Self::CursorJson | Self::ClaudeCodeJson => "mcpServers",
        }
    }

    /// Whether the adapter projects explicit tool allow and deny rules.
    pub fn supports_tool_rules(self) -> bool {
        matches!(self, Self::CodexToml)
    }
}

/// Supported script syntax.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Language {
    /// Python source.
    Python,
    /// Shell source.
    Shell,
}

impl Language {
    /// Select supported syntax from a direct script filename.
    pub fn from_filename(name: &str) -> Option<Self> {
        let (stem, extension) = name.rsplit_once('.')?;
        if stem.is_empty() {
            return None;
        }
        match extension {
            "py" => Some(Self::Python),
            "sh" | "bash" => Some(Self::Shell),
            _ => None,
        }
    }
}
