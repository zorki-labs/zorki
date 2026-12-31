use std::fmt;

use crate::base::MAX_INPUT_BYTES;
use crate::model::{Setting, SourceRole};

/// A safe error for one configuration source. Upstream parser errors are not retained.
#[derive(Debug, Eq, PartialEq)]
pub struct AnalysisError {
    /// The failing source's role.
    pub role: SourceRole,
    /// The caller-provided display label.
    pub label: String,
    /// The typed reason for the failure.
    pub kind: ErrorKind,
}

/// A failure to analyze the selected configuration.
#[derive(Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The source exceeded the input byte limit.
    InputTooLarge,
    /// The input contains invalid UTF-8.
    InvalidUtf8 {
        /// Zero-based byte offset of the invalid sequence.
        offset: usize,
    },
    /// The TOML parser rejected the document.
    InvalidToml {
        /// Zero-based byte offset when provided by the parser.
        offset: Option<usize>,
    },
    /// The JSON parser rejected the document.
    InvalidJson {
        /// One-based line number.
        line: usize,
        /// Column reported by the parser.
        column: usize,
    },
    /// An inspected JSON object contains a repeated member name.
    DuplicateJsonKey,
    /// The two inputs describe different assistant formats.
    DifferentFormats,
    /// A supported setting has an unexpected type.
    InvalidSetting {
        /// Server identity when the malformed setting belongs to a server.
        server: Option<String>,
        /// The recognized setting.
        setting: Setting,
    },
}

impl fmt::Display for AnalysisError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let role = match self.role {
            SourceRole::Current => "current",
            SourceRole::Before => "before",
            SourceRole::After => "after",
        };
        write!(out, "{role} source {:?}: ", self.label)?;
        self.kind.fmt(out)
    }
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErrorKind::InputTooLarge => write!(out, "input exceeds {MAX_INPUT_BYTES} bytes"),
            ErrorKind::InvalidUtf8 { offset } => write!(out, "invalid UTF-8 at byte {offset}"),
            ErrorKind::InvalidToml { offset: None } => out.write_str("invalid TOML"),
            ErrorKind::InvalidToml {
                offset: Some(offset),
            } => {
                write!(out, "invalid TOML at byte {offset}")
            }
            ErrorKind::InvalidJson { line, column } => {
                write!(out, "invalid JSON at line {line}, column {column}")
            }
            ErrorKind::DuplicateJsonKey => out.write_str("duplicate key in JSON object"),
            ErrorKind::DifferentFormats => out.write_str("source formats do not match"),
            ErrorKind::InvalidSetting { server, setting } => {
                let (key, expected) = match setting {
                    Setting::McpServers => ("mcp_servers", "a table"),
                    Setting::Server => ("server entry", "a table"),
                    Setting::JsonRoot => ("JSON root", "an object"),
                    Setting::JsonMcpServers => ("mcpServers", "an object"),
                    Setting::JsonServer => ("server entry", "an object"),
                    Setting::Command => ("command", "a string"),
                    Setting::Url => ("url", "a string"),
                    Setting::TransportType => ("type", "a string"),
                    Setting::Enabled => ("enabled", "a boolean"),
                    Setting::EnabledTools => ("enabled_tools", "an array of strings"),
                    Setting::DisabledTools => ("disabled_tools", "an array of strings"),
                };
                if let Some(server) = server {
                    write!(out, "server {server:?}: ")?;
                }
                write!(out, "invalid {key}, expected {expected}")
            }
        }
    }
}

impl std::error::Error for AnalysisError {}
