use std::collections::BTreeMap;

use toml::de::{DeTable, DeValue};

use crate::error::ErrorKind;
use crate::model::{Server, Setting, Snapshot, Source, SourceRole, ToolRule, Transport, Warning};

pub(crate) fn parse(source: &Source<'_>, role: SourceRole) -> Result<Snapshot, ErrorKind> {
    let document = std::str::from_utf8(source.bytes).map_err(|error| ErrorKind::InvalidUtf8 {
        offset: error.valid_up_to(),
    })?;
    // Keep literal keys intact by projecting directly from the parsed document.
    let mut root = DeTable::parse(document)
        .map_err(|error| ErrorKind::InvalidToml {
            offset: error.span().map(|span| span.start),
        })?
        .into_inner();
    let entries = take(&mut root, "mcp_servers");
    let mut snapshot = Snapshot {
        format: source.format,
        role,
        label: source.label.to_owned(),
        has_server_section: entries.is_some(),
        servers: BTreeMap::new(),
        warnings: Vec::new(),
    };
    if !root.is_empty() {
        snapshot.warnings.push(Warning::OtherTopLevelSettings);
    }

    if let Some(entries) = entries {
        let DeValue::Table(entries) = entries else {
            return Err(ErrorKind::InvalidSetting {
                server: None,
                setting: Setting::McpServers,
            });
        };
        for (name, entry) in entries {
            let name = name.into_inner();
            let server = parse_server(&name, entry.into_inner(), &mut snapshot.warnings)?;
            snapshot.servers.insert(name.into_owned(), server);
        }
    }
    Ok(snapshot)
}

fn parse_server(
    name: &str,
    entry: DeValue<'_>,
    warnings: &mut Vec<Warning>,
) -> Result<Server, ErrorKind> {
    let invalid = |setting| ErrorKind::InvalidSetting {
        server: Some(name.to_owned()),
        setting,
    };
    let DeValue::Table(mut table) = entry else {
        return Err(invalid(Setting::Server));
    };
    let command =
        has_string(take(&mut table, "command")).map_err(|()| invalid(Setting::Command))?;
    let url = has_string(take(&mut table, "url")).map_err(|()| invalid(Setting::Url))?;
    let transport = match (command, url) {
        (true, false) => Transport::Stdio,
        (false, true) => Transport::StreamableHttp,
        (false, false) => {
            warnings.push(Warning::MissingTransport(name.to_owned()));
            Transport::Unspecified
        }
        (true, true) => {
            warnings.push(Warning::AmbiguousTransport(name.to_owned()));
            Transport::Ambiguous
        }
    };
    let enabled = take(&mut table, "enabled")
        .map(|value| value.as_bool().ok_or_else(|| invalid(Setting::Enabled)))
        .transpose()?;
    let allow = list(take(&mut table, "enabled_tools"), || {
        invalid(Setting::EnabledTools)
    })?;
    let deny = list(take(&mut table, "disabled_tools"), || {
        invalid(Setting::DisabledTools)
    })?;

    if !table.is_empty() {
        warnings.push(Warning::OtherServerSettings(name.to_owned()));
    }
    let has_allow_list = allow.is_some();
    let has_deny_list = deny.is_some();
    let mut tools: BTreeMap<_, _> = allow
        .into_iter()
        .flatten()
        .map(|name| (name, ToolRule::Listed))
        .collect();
    for tool in deny.into_iter().flatten() {
        tools
            .entry(tool)
            .and_modify(|rule| {
                if rule.is_listed() {
                    *rule = ToolRule::ListedAndExcluded;
                }
            })
            .or_insert(ToolRule::Excluded);
    }
    Ok(Server {
        enabled,
        default_enabled: Some(true),
        transport,
        has_allow_list,
        has_deny_list,
        tools,
    })
}

fn take<'a>(table: &mut DeTable<'a>, key: &str) -> Option<DeValue<'a>> {
    table.remove(key).map(|value| value.into_inner())
}

fn has_string(value: Option<DeValue<'_>>) -> Result<bool, ()> {
    match value {
        None => Ok(false),
        Some(DeValue::String(_)) => Ok(true),
        Some(_) => Err(()),
    }
}

fn list(
    value: Option<DeValue<'_>>,
    invalid: impl Fn() -> ErrorKind,
) -> Result<Option<Vec<String>>, ErrorKind> {
    let Some(value) = value else {
        return Ok(None);
    };
    let DeValue::Array(values) = value else {
        return Err(invalid());
    };
    values
        .into_iter()
        .map(|value| match value.into_inner() {
            DeValue::String(name) => Ok(name.into_owned()),
            _ => Err(invalid()),
        })
        .collect::<Result<_, _>>()
        .map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_list_preserves_empty_and_missing() {
        let invalid = || ErrorKind::InvalidSetting {
            server: None,
            setting: Setting::EnabledTools,
        };
        assert_eq!(list(None, invalid).unwrap(), None);
        assert_eq!(
            list(Some(DeValue::Array(toml::de::DeArray::new())), invalid).unwrap(),
            Some(Vec::new())
        );
    }
}
