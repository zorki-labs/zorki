use zorki_core::mcp::{ErrorKind, Format, Setting, Source, Transport, Warning, diff, scan};

#[test]
fn json_adapters_reject_repeated_keys_in_every_projected_object() {
    for format in [Format::CursorJson, Format::ClaudeCodeJson] {
        for document in [
            br#"{"mcpServers":{},"mcpServers":{"synthetic_name":{}}}"#.as_slice(),
            br#"{"mcpServers":{"synthetic_name":{},"synthetic\u005fname":{}}}"#,
            br#"{"mcpServers":{"synthetic_name":{"command":"synthetic_first","command":"synthetic_last"}}}"#,
        ] {
            let failure = scan(Source::new(format, "example.json", document)).unwrap_err();
            assert_eq!(failure.kind, ErrorKind::DuplicateJsonKey);
            assert!(failure.to_string().contains("duplicate key in JSON object"));
            assert!(!format!("{failure:?} {failure}").contains("synthetic_"));
        }
    }
}

#[test]
fn json_adapters_do_not_inspect_keys_inside_ignored_values() {
    let document = br#"{
        "mcpServers":{"example":{"command":"synthetic_command","env":{"synthetic_key":1,"synthetic_key":2}}},
        "other":{"synthetic_key":1,"synthetic_key":2}
    }"#;
    for format in [Format::CursorJson, Format::ClaudeCodeJson] {
        let report = scan(Source::new(format, "example.json", document)).unwrap();
        assert_eq!(
            report.after().servers["example"].transport,
            Transport::Stdio
        );
        assert!(!format!("{report:?}").contains("synthetic_"));
    }
}

#[test]
fn cursor_projects_command_and_generic_remote_without_inventing_enabled_tools() {
    let report = scan(Source::new(
        Format::CursorJson,
        "cursor.json",
        br#"{
          "mcpServers": {
            "remote": { "url": "https://example.invalid/synthetic_url_secret", "headers": {"Authorization": "synthetic_header_secret"} },
            "local": { "command": "synthetic_command_secret", "enabled": true, "enabled_tools": ["synthetic_ignored_rule"] },
            "both": { "command": "synthetic_command_secret", "url": "https://example.invalid" },
            "unknown": {}
          }
        }"#,
    ))
    .unwrap();
    let snapshot = report.after();
    assert_eq!(snapshot.servers["remote"].transport, Transport::Remote);
    assert_eq!(snapshot.servers["local"].transport, Transport::Stdio);
    assert_eq!(snapshot.servers["both"].transport, Transport::Ambiguous);
    assert_eq!(
        snapshot.servers["unknown"].transport,
        Transport::Unspecified
    );
    for server in snapshot.servers.values() {
        assert_eq!(server.declared_enabled(), None);
        assert!(!server.is_enabled());
        assert!(!server.has_allow_list && !server.has_deny_list);
        assert!(server.tools.is_empty());
    }
    let debug = format!("{report:?}");
    assert!(!debug.contains("_secret"));
    assert!(!debug.contains("synthetic_ignored_rule"));
}

#[test]
fn claude_code_uses_its_own_transport_discriminator_and_root_scope() {
    let report = scan(Source::new(
        Format::ClaudeCodeJson,
        "claude.json",
        br#"{
          "mcpServers": {
            "local": { "command": "synthetic_command" },
            "http": { "type": "http", "url": "https://example.invalid" },
            "alias": { "type": "streamable-http", "url": "https://example.invalid" },
            "events": { "type": "sse", "url": "https://example.invalid" },
            "socket": { "type": "ws", "url": "wss://example.invalid" },
            "missing_type": { "url": "https://example.invalid" },
            "unsupported_type": { "type": "synthetic_private_type", "url": "https://example.invalid" }
          },
          "projects": { "/synthetic-private-project": { "mcpServers": { "project_secret": {} } } }
        }"#,
    ))
    .unwrap();
    let snapshot = report.after();
    for (name, transport) in [
        ("local", Transport::Stdio),
        ("http", Transport::StreamableHttp),
        ("alias", Transport::StreamableHttp),
        ("events", Transport::Sse),
        ("socket", Transport::WebSocket),
        ("missing_type", Transport::Unspecified),
        ("unsupported_type", Transport::Unspecified),
    ] {
        assert_eq!(snapshot.servers[name].transport, transport);
    }
    assert!(snapshot.warnings.contains(&Warning::OtherTopLevelSettings));
    assert!(
        snapshot
            .warnings
            .contains(&Warning::UnknownTransport("missing_type".into()))
    );
    let debug = format!("{report:?}");
    for private in [
        "synthetic-private-project",
        "project_secret",
        "synthetic_private_type",
    ] {
        assert!(!debug.contains(private));
    }
}

#[test]
fn json_keeps_absent_and_empty_sections_distinct_and_reports_safe_errors() {
    for format in [Format::CursorJson, Format::ClaudeCodeJson] {
        for (contents, present) in [(b"{}".as_slice(), false), (b"{\"mcpServers\":{}}", true)] {
            let report = scan(Source::new(format, "fixture.json", contents)).unwrap();
            assert_eq!(report.after().has_server_section, present);
            assert!(report.after().servers.is_empty());
        }
        let error = scan(Source::new(
            format,
            "fixture.json",
            br#"{"mcpServers":null}"#,
        ))
        .unwrap_err();
        assert!(matches!(
            error.kind,
            ErrorKind::InvalidSetting {
                setting: Setting::JsonMcpServers,
                ..
            }
        ));
        let bad = scan(Source::new(
            format,
            "fixture.json",
            br#"{"projects":"synthetic_secret"#,
        ))
        .unwrap_err();
        assert!(matches!(bad.kind, ErrorKind::InvalidJson { .. }));
        assert!(!bad.to_string().contains("synthetic_secret"));
    }
}

#[test]
fn comparison_rejects_mixed_assistants() {
    let bytes = br#"{"mcpServers":{}}"#;
    let error = diff(
        Source::new(Format::CursorJson, "before.json", bytes),
        Source::new(Format::ClaudeCodeJson, "after.json", bytes),
    )
    .unwrap_err();
    assert_eq!(error.kind, ErrorKind::DifferentFormats);
}
