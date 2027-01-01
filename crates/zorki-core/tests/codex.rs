use std::fmt::Write as _;

use zorki_core::MAX_INPUT_BYTES;
use zorki_core::mcp::{
    ChangeKind, ErrorKind, Format, ServerChanges, Setting, Source, SourceRole, ToolRule, Transport,
    Warning, diff, scan,
};

const BEFORE: &[u8] = include_bytes!("../../../examples/codex/before.toml");
const AFTER: &[u8] = include_bytes!("../../../examples/codex/after.toml");

fn source(bytes: &[u8]) -> Source<'_> {
    Source::new(Format::CodexToml, "config.toml", bytes)
}

#[test]
fn demo_adds_only_issues_update_and_docs_stays_disabled() {
    let report = diff(source(BEFORE), source(AFTER)).unwrap();

    assert_eq!(
        report.changes(),
        &[ServerChanges {
            server: "tracker".into(),
            kinds: vec![ChangeKind::ToolRuleChanged("issues.update".into())],
        }]
    );
    let before = report.before().unwrap();
    let after = report.after();
    assert_eq!(before.role, SourceRole::Before);
    assert_eq!(after.role, SourceRole::After);
    assert_eq!(before.label, after.label);
    assert_eq!(
        after.servers["tracker"].tools["issues.update"],
        ToolRule::Listed
    );
    assert_eq!(before.servers["docs"], after.servers["docs"]);
    assert!(!after.servers["docs"].is_enabled());
}

#[test]
fn equivalent_filters_are_unchanged() {
    let before = br#"
[mcp_servers.tracker]
command = "synthetic-tool"
enabled_tools = ["read", "write"]
"#;
    let after = br#"
[mcp_servers.tracker]
enabled = true
disabled_tools = []
enabled_tools = ["write", "read", "write"]
command = "synthetic-tool-v2"
"#;

    assert!(
        diff(source(before), source(after))
            .unwrap()
            .changes()
            .is_empty()
    );
    assert!(
        diff(source(after), source(after))
            .unwrap()
            .changes()
            .is_empty()
    );
}

#[test]
fn deny_list_takes_precedence_and_keeps_exclusion_only_names() {
    let config = br#"
[mcp_servers.tracker]
url = "https://tracker.example.invalid/mcp"
enabled_tools = ["read", "write"]
disabled_tools = ["write", "remove", "remove", "write"]
"#;
    let report = scan(source(config)).unwrap();
    let server = &report.after().servers["tracker"];
    assert_eq!(server.tools["read"], ToolRule::Listed);
    assert_eq!(server.tools["write"], ToolRule::ListedAndExcluded);
    assert_eq!(server.tools["remove"], ToolRule::Excluded);
    assert!(server.tools["write"].is_excluded());
    assert!(server.has_deny_list);
}

#[test]
fn removing_an_empty_allow_list_changes_the_filter() {
    let before = br#"
[mcp_servers.sample]
command = "synthetic-tool"
enabled_tools = []
"#;
    let after = br#"
[mcp_servers.sample]
command = "synthetic-tool"
"#;
    let report = diff(source(before), source(after)).unwrap();
    assert_eq!(
        report.changes(),
        &[ServerChanges {
            server: "sample".into(),
            kinds: vec![ChangeKind::AllowListChanged],
        }]
    );
    assert!(!report.after().servers["sample"].has_allow_list);
    assert!(report.after().servers["sample"].tools.is_empty());
}

#[test]
fn server_changes_have_stable_order_and_preserve_both_snapshots() {
    let before = br#"
[mcp_servers.z_remove]
command = "placeholder"
[mcp_servers.middle]
command = "placeholder"
"#;
    let after = br#"
[mcp_servers.middle]
url = "https://example.invalid"
enabled = false
[mcp_servers.a_new]
command = "placeholder"
"#;
    let report = diff(source(before), source(after)).unwrap();
    let changes: Vec<_> = report
        .changes()
        .iter()
        .map(|group| (group.server.as_str(), group.kinds.as_slice()))
        .collect();
    use ChangeKind::*;
    assert_eq!(
        changes,
        [
            ("a_new", &[ServerAdded][..]),
            ("middle", &[ServerDisabled, TransportChanged][..]),
            ("z_remove", &[ServerRemoved][..]),
        ]
    );
    assert!(report.before().unwrap().servers.contains_key("z_remove"));
    assert!(!report.after().servers.contains_key("z_remove"));
    assert_eq!(
        report.after().servers["middle"].transport,
        Transport::StreamableHttp
    );
}

#[test]
fn many_tool_changes_share_one_long_server_name() {
    let server = "s".repeat(32 * 1024);
    let count = 4_096;
    let header = format!("[mcp_servers.\"{server}\"]\ncommand = \"placeholder\"\n");
    let before = format!("{header}enabled_tools = []\n");
    let mut after = format!("{header}enabled_tools = [\n");
    for index in 0..count {
        writeln!(after, "\"tool_{index:04}\",").unwrap();
    }
    after.push_str("]\n");

    let report = diff(source(before.as_bytes()), source(after.as_bytes())).unwrap();
    let [group] = report.changes() else {
        panic!("expected exactly one server change group");
    };
    assert_eq!(group.server, server);
    assert_eq!(report.change_count(), count);
    assert_eq!(
        group.kinds.last(),
        Some(&ChangeKind::ToolRuleChanged("tool_4095".into()))
    );
}

#[test]
fn warnings_declare_scope_without_exposing_other_settings() {
    let config = br#"
synthetic_top_level_secret = "synthetic_value_secret"

[mcp_servers.both]
command = "synthetic_command_secret"
url = "https://example.invalid/synthetic_url_secret"
http_headers = { Authorization = "synthetic_header_secret" }
[mcp_servers.missing]
enabled = false
"#;
    let report = scan(source(config)).unwrap();
    assert_eq!(
        report.after().warnings,
        [
            Warning::OtherTopLevelSettings,
            Warning::AmbiguousTransport("both".into()),
            Warning::OtherServerSettings("both".into()),
            Warning::MissingTransport("missing".into()),
        ]
    );
    assert!(!format!("{report:?}").contains("_secret"));
}

#[test]
fn datetime_marker_like_keys_in_ignored_tables_stay_literal() {
    let config = br#"
[other]
"$__toml_private_datetime" = "synthetic_other_secret"

[mcp_servers.tracker]
command = "placeholder"
enabled_tools = ["issues.read"]

[mcp_servers.tracker.custom]
"$__toml_private_datetime" = "synthetic_server_secret"
"#;

    let report = scan(source(config)).unwrap();
    assert_eq!(
        report.after().warnings,
        [
            Warning::OtherTopLevelSettings,
            Warning::OtherServerSettings("tracker".into()),
        ]
    );
    assert_eq!(
        report.after().servers["tracker"].tools["issues.read"],
        ToolRule::Listed
    );
    assert!(!format!("{report:?}").contains("_secret"));
}

#[test]
fn empty_and_absent_sections_have_distinct_coverage() {
    let report = diff(source(b""), source(b"[mcp_servers]")).unwrap();
    assert!(!report.before().unwrap().has_server_section);
    assert!(report.after().has_server_section);
    assert!(report.changes().is_empty());
}

#[test]
fn invalid_toml_aborts_a_diff_without_source_text() {
    let invalid = b"[mcp_servers.tracker]\nurl = \"synthetic_secret";
    let error = diff(source(BEFORE), source(invalid)).unwrap_err();
    assert_eq!(error.role, SourceRole::After);
    assert!(matches!(
        error.kind,
        ErrorKind::InvalidToml { offset: Some(_) }
    ));
    assert!(!error.to_string().contains("synthetic_secret"));
    assert!(!format!("{error:?}").contains("synthetic_secret"));
    assert!(std::error::Error::source(&error).is_none());
}

#[test]
fn mistyped_supported_fields_are_rejected() {
    let invalid_inputs: &[(&[u8], Setting)] = &[
        (b"mcp_servers = 12", Setting::McpServers),
        (b"[mcp_servers]\nsample = []", Setting::Server),
        (b"[mcp_servers.sample]\ncommand = false", Setting::Command),
        (b"[mcp_servers.sample]\nurl = 8", Setting::Url),
        (
            b"[mcp_servers.sample]\nenabled = 'synthetic_secret'",
            Setting::Enabled,
        ),
        (
            b"[mcp_servers.sample]\nenabled_tools = ['read', 9]",
            Setting::EnabledTools,
        ),
        (
            b"[mcp_servers.sample]\ndisabled_tools = 'read'",
            Setting::DisabledTools,
        ),
    ];
    for &(invalid, expected) in invalid_inputs {
        let error = scan(source(invalid)).unwrap_err();
        assert!(
            matches!(error.kind, ErrorKind::InvalidSetting { setting, .. } if setting == expected)
        );
        assert!(!error.to_string().contains("synthetic_secret"));
    }
}

#[test]
fn input_limits_apply_to_library_callers() {
    assert!(matches!(
        scan(source(&[b' ', 0xff])).unwrap_err().kind,
        ErrorKind::InvalidUtf8 { offset: 1 }
    ));
    assert!(scan(source(&vec![b' '; MAX_INPUT_BYTES])).is_ok());
    assert_eq!(
        scan(source(&vec![b' '; MAX_INPUT_BYTES + 1]))
            .unwrap_err()
            .kind,
        ErrorKind::InputTooLarge
    );
    let deeply_nested = format!("value = {}0{}", "[".repeat(1_000), "]".repeat(1_000));
    assert!(matches!(
        scan(source(deeply_nested.as_bytes())).unwrap_err().kind,
        ErrorKind::InvalidToml { .. }
    ));
}

#[test]
fn report_owns_identifiers_and_labels_after_inputs_are_dropped() {
    let report = {
        let label = String::from("chosen.toml");
        let bytes = Vec::from(AFTER);
        scan(Source::new(Format::CodexToml, &label, &bytes)).unwrap()
    };
    assert_eq!(report.after().label, "chosen.toml");
    assert!(
        report.after().servers["tracker"]
            .tools
            .contains_key("issues.update")
    );
}
