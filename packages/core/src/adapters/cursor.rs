use crate::error::ErrorKind;
use crate::model::{Snapshot, Source, SourceRole, Transport};

use super::json;

pub(super) fn parse(source: &Source<'_>, role: SourceRole) -> Result<Snapshot, ErrorKind> {
    json::parse(source, role, false, |command, _| {
        Some(if command {
            Transport::Stdio
        } else {
            Transport::Remote
        })
    })
}
