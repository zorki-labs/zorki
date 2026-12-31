//! Analysis and comparison of supported MCP configuration formats.

use crate::base::MAX_INPUT_BYTES;
use crate::{adapters, diff};

pub use crate::base::Format;
pub use crate::error::{AnalysisError, ErrorKind};
pub use crate::model::{
    ChangeKind, Report, Server, ServerChanges, Setting, Snapshot, Source, SourceRole, ToolRule,
    Transport, Warning,
};

/// Analyze a selected configuration in memory.
///
/// # Errors
///
/// Returns a safe, typed failure if the input exceeds the limit, is invalid
/// UTF-8, TOML, or JSON, or contains a malformed supported setting.
pub fn scan(source: Source<'_>) -> Result<Report, AnalysisError> {
    let current = parse(&source, SourceRole::Current)?;
    Ok(Report::new(None, current, Vec::new()))
}

/// Compare two snapshots of the same kind of configuration.
///
/// # Errors
///
/// Returns the first analysis failure, with its source role. A failed
/// comparison yields no partial report.
pub fn diff(before: Source<'_>, after: Source<'_>) -> Result<Report, AnalysisError> {
    if before.format != after.format {
        return Err(AnalysisError {
            role: SourceRole::After,
            label: after.label.to_owned(),
            kind: ErrorKind::DifferentFormats,
        });
    }
    let before = parse(&before, SourceRole::Before)?;
    let after = parse(&after, SourceRole::After)?;
    let changes = diff::compare(&before, &after);
    Ok(Report::new(Some(before), after, changes))
}

fn parse(source: &Source<'_>, role: SourceRole) -> Result<Snapshot, AnalysisError> {
    let result = if source.bytes.len() > MAX_INPUT_BYTES {
        Err(ErrorKind::InputTooLarge)
    } else {
        adapters::parse(source, role)
    };
    result.map_err(|kind| AnalysisError {
        role,
        label: source.label.to_owned(),
        kind,
    })
}
