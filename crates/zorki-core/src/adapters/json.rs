use std::collections::BTreeMap;
use std::fmt;

use serde::de::{Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;

use crate::error::ErrorKind;
use crate::model::{Server, Setting, Snapshot, Source, SourceRole, Transport, Warning};

type Object<'a> = BTreeMap<String, &'a RawValue>;

struct UniqueObject;

impl<'a> Visitor<'a> for UniqueObject {
    type Value = Option<Object<'a>>;

    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("a JSON object")
    }

    fn visit_map<A: MapAccess<'a>>(self, mut entries: A) -> Result<Self::Value, A::Error> {
        let mut fields = BTreeMap::new();
        let mut duplicate = false;
        while let Some((key, value)) = entries.next_entry()? {
            duplicate |= fields.insert(key, value).is_some();
        }
        Ok((!duplicate).then_some(fields))
    }
}

pub(super) fn parse(
    source: &Source<'_>,
    role: SourceRole,
    reads_transport_type: bool,
    classify_transport: impl Fn(bool, Option<&str>) -> Option<Transport>,
) -> Result<Snapshot, ErrorKind> {
    let document = std::str::from_utf8(source.bytes).map_err(|error| ErrorKind::InvalidUtf8 {
        offset: error.valid_up_to(),
    })?;
    let value = serde_json::from_str(document).map_err(syntax_error)?;
    let mut root = object(value, Setting::JsonRoot, None)?;
    let entries = root.remove(source.format.server_section());
    let mut warnings = Vec::new();
    if !root.is_empty() {
        warnings.push(Warning::OtherTopLevelSettings);
    }

    let mut servers = BTreeMap::new();
    if let Some(entries) = entries {
        for (name, entry) in object(entries, Setting::JsonMcpServers, None)? {
            let server = parse_server(
                &name,
                entry,
                &mut warnings,
                reads_transport_type,
                &classify_transport,
            )?;
            servers.insert(name, server);
        }
    }
    Ok(Snapshot {
        format: source.format,
        role,
        label: source.label.into(),
        has_server_section: entries.is_some(),
        servers,
        warnings,
    })
}

fn object<'a>(
    value: &'a RawValue,
    setting: Setting,
    server: Option<&str>,
) -> Result<Object<'a>, ErrorKind> {
    // Unknown values stay borrowed and are discarded without building a nested value tree.
    if !value.get().starts_with('{') {
        return Err(invalid_setting(setting, server));
    }
    let mut parser = serde_json::Deserializer::from_str(value.get());
    parser
        .deserialize_map(UniqueObject)
        .map_err(syntax_error)?
        .ok_or(ErrorKind::DuplicateJsonKey)
}

fn parse_server(
    name: &str,
    entry: &RawValue,
    warnings: &mut Vec<Warning>,
    reads_transport_type: bool,
    classify_transport: impl Fn(bool, Option<&str>) -> Option<Transport>,
) -> Result<Server, ErrorKind> {
    let mut fields = object(entry, Setting::JsonServer, Some(name))?;
    let command = string_field(&mut fields, "command", Setting::Command, name)?.is_some();
    let url = string_field(&mut fields, "url", Setting::Url, name)?.is_some();
    let explicit = if reads_transport_type {
        string_field(&mut fields, "type", Setting::TransportType, name)?
            .map(serde_json::from_str::<String>)
            .transpose()
            .map_err(syntax_error)?
    } else {
        None
    };
    if !fields.is_empty() {
        warnings.push(Warning::OtherServerSettings(name.to_owned()));
    }

    let transport = match (command, url) {
        (true, true) => {
            warnings.push(Warning::AmbiguousTransport(name.to_owned()));
            Transport::Ambiguous
        }
        (false, false) => {
            warnings.push(Warning::MissingTransport(name.to_owned()));
            Transport::Unspecified
        }
        _ => classify_transport(command, explicit.as_deref()).unwrap_or_else(|| {
            warnings.push(Warning::UnknownTransport(name.to_owned()));
            Transport::Unspecified
        }),
    };

    Ok(Server {
        enabled: None,
        default_enabled: None,
        transport,
        has_allow_list: false,
        has_deny_list: false,
        tools: BTreeMap::new(),
    })
}

fn string_field<'a>(
    fields: &mut Object<'a>,
    key: &str,
    setting: Setting,
    name: &str,
) -> Result<Option<&'a str>, ErrorKind> {
    let value = fields.remove(key).map(RawValue::get);
    if value.is_some_and(|value| !value.starts_with('"')) {
        return Err(invalid_setting(setting, Some(name)));
    }
    Ok(value)
}

fn invalid_setting(setting: Setting, server: Option<&str>) -> ErrorKind {
    ErrorKind::InvalidSetting {
        server: server.map(str::to_owned),
        setting,
    }
}

fn syntax_error(error: serde_json::Error) -> ErrorKind {
    ErrorKind::InvalidJson {
        line: error.line(),
        column: error.column(),
    }
}
