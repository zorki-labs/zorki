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

/// Extensions of source, notebook and executable formats without an analyzer.
/// Python and shell appear here for names that `Language` does not select.
const CODE_EXTENSIONS: &[&str] = &[
    "applescript",
    "awk",
    "bash",
    "bat",
    "c",
    "cc",
    "cjs",
    "class",
    "clj",
    "cmd",
    "com",
    "cpp",
    "cs",
    "csh",
    "cts",
    "cxx",
    "dart",
    "dll",
    "dylib",
    "ex",
    "exe",
    "exs",
    "fish",
    "fs",
    "go",
    "groovy",
    "h",
    "hpp",
    "hs",
    "ipynb",
    "jar",
    "java",
    "jl",
    "js",
    "jsx",
    "ksh",
    "kt",
    "kts",
    "lua",
    "m",
    "mjs",
    "ml",
    "mm",
    "mts",
    "nim",
    "node",
    "nu",
    "php",
    "pl",
    "pm",
    "ps1",
    "psm1",
    "py",
    "pyc",
    "pyd",
    "pyw",
    "pyz",
    "r",
    "rb",
    "rs",
    "sc",
    "scala",
    "scpt",
    "sh",
    "so",
    "sql",
    "svelte",
    "swift",
    "tcl",
    "ts",
    "tsx",
    "vbs",
    "vue",
    "wasm",
    "wsf",
    "zig",
    "zsh",
];

/// Names without an extension that conventionally hold settings or prose.
const RESOURCE_NAMES: &[&str] = &[
    ".clang-format",
    ".coveragerc",
    ".dockerignore",
    ".DS_Store",
    ".editorconfig",
    ".env",
    ".eslintignore",
    ".flake8",
    ".gitattributes",
    ".gitignore",
    ".gitkeep",
    ".gitmodules",
    ".keep",
    ".node-version",
    ".npmignore",
    ".npmrc",
    ".nvmrc",
    ".prettierignore",
    ".prettierrc",
    ".pylintrc",
    ".python-version",
    ".ruby-version",
    ".shellcheckrc",
    ".tool-versions",
    "AUTHORS",
    "CHANGELOG",
    "CODEOWNERS",
    "CONTRIBUTING",
    "COPYING",
    "LICENCE",
    "LICENSE",
    "NOTICE",
    "README",
    "VERSION",
];

/// Whether a filename can identify code, including supported languages.
///
/// A name without an extension stays ambiguous because its content is not read.
/// Leading dots mark a hidden file and do not introduce an extension.
pub(crate) fn may_be_code(name: &str) -> bool {
    if RESOURCE_NAMES
        .iter()
        .any(|known| known.eq_ignore_ascii_case(name))
    {
        return false;
    }
    match name.trim_start_matches('.').rsplit_once('.') {
        None | Some((_, "")) => true,
        Some((_, extension)) => CODE_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()),
    }
}

#[cfg(test)]
mod tests {
    use super::may_be_code;

    #[test]
    fn names_identify_possible_code_without_reading_files() {
        for name in [
            "run.py",
            "run.JS",
            "index.ts",
            "install.sh",
            "deploy",
            ".deploy",
            "..deploy",
            ".deploy.js",
            ".envrc",
            ".bashrc",
            "deploy.",
            "Makefile",
            ".py",
        ] {
            assert!(may_be_code(name), "{name}");
        }
        for name in [
            "logo.png",
            "guide.md",
            "data.json",
            "notes.txt",
            ".gitignore",
            ".DS_Store",
            ".eslintrc.json",
            ".env",
            ".env.local",
            "LICENSE",
            "license",
            "README",
        ] {
            assert!(!may_be_code(name), "{name}");
        }
    }
}
