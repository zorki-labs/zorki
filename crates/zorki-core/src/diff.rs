use std::collections::BTreeSet;

use crate::model::{ChangeKind, Server, ServerChanges, Snapshot};

pub(crate) fn compare(before: &Snapshot, after: &Snapshot) -> Vec<ServerChanges> {
    let mut changes = Vec::new();
    let names: BTreeSet<_> = before.servers.keys().chain(after.servers.keys()).collect();

    for name in names {
        let kinds = match (before.servers.get(name), after.servers.get(name)) {
            (None, Some(_)) => vec![ChangeKind::ServerAdded],
            (Some(_), None) => vec![ChangeKind::ServerRemoved],
            (Some(old), Some(new)) => compare_server(old, new),
            (None, None) => continue,
        };
        if !kinds.is_empty() {
            changes.push(ServerChanges {
                server: name.to_owned(),
                kinds,
            });
        }
    }
    changes
}

pub(crate) fn compare_server(old: &Server, new: &Server) -> Vec<ChangeKind> {
    let mut kinds = Vec::new();
    match (old.declared_enabled(), new.declared_enabled()) {
        (Some(false), Some(true)) => kinds.push(ChangeKind::ServerEnabled),
        (Some(true), Some(false)) => kinds.push(ChangeKind::ServerDisabled),
        _ => {}
    }
    if old.transport != new.transport {
        kinds.push(ChangeKind::TransportChanged);
    }
    if old.has_allow_list != new.has_allow_list {
        kinds.push(ChangeKind::AllowListChanged);
    }
    let tools: BTreeSet<_> = old.tools.keys().chain(new.tools.keys()).collect();
    for tool in tools {
        if old.tools.get(tool) != new.tools.get(tool) {
            kinds.push(ChangeKind::ToolRuleChanged(tool.to_owned()));
        }
    }
    kinds
}
