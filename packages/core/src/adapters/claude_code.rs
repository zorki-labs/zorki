use crate::error::ErrorKind;
use crate::model::{Snapshot, Source, SourceRole, Transport};

use super::json;

pub(super) fn parse(source: &Source<'_>, role: SourceRole) -> Result<Snapshot, ErrorKind> {
    json::parse(source, role, true, |command, explicit| {
        match (command, explicit) {
            (true, None | Some("stdio")) => Some(Transport::Stdio),
            (false, Some("http" | "streamable-http")) => Some(Transport::StreamableHttp),
            (false, Some("sse")) => Some(Transport::Sse),
            (false, Some("ws")) => Some(Transport::WebSocket),
            _ => None,
        }
    })
}
