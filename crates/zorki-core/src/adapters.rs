mod claude_code;
mod codex;
mod cursor;
mod json;

use crate::base::Format;
use crate::error::ErrorKind;
use crate::model::{Snapshot, Source, SourceRole};

pub(crate) fn parse(source: &Source<'_>, role: SourceRole) -> Result<Snapshot, ErrorKind> {
    match source.format {
        Format::CodexToml => codex::parse(source, role),
        Format::ClaudeCodeJson => claude_code::parse(source, role),
        Format::CursorJson => cursor::parse(source, role),
    }
}
