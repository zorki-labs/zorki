use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use prost::Message as _;
use tokio::sync::Notify;
use tower::ServiceExt as _;

use super::*;

const AUTHORITY: &str = "127.0.0.1:41234";
const ORIGIN: &str = "http://127.0.0.1:41234";
const INITIAL: &str = "/zorki.v1.Analysis/Initial";
const ANALYZE: &str = "/zorki.v1.Analysis/Analyze";
const DEMO: &str = "/zorki.v1.Analysis/Demo";

fn test_router() -> (Router, Arc<Session>, Arc<Notify>) {
    let report = crate::demo_report().expect("demo report");
    let session = Arc::new(Session::new(AUTHORITY.into()).unwrap());
    let opened = Arc::new(Notify::new());
    (
        routes(
            session.clone(),
            projection::project(&report, true),
            opened.clone(),
        ),
        session,
        opened,
    )
}

fn authorized(path: &str, session: &Session) -> axum::http::request::Builder {
    let url = session.browser_url();
    let (_, token) = url.split_once("#session=").unwrap();
    Request::post(path)
        .header("host", AUTHORITY)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/grpc-web+proto")
}

fn upload(filename: &str, contents: &[u8]) -> wire::InputFile {
    wire::InputFile {
        filename: filename.into(),
        contents: contents.to_vec(),
    }
}

fn frame(message: impl prost::Message) -> Body {
    let payload = message.encode_to_vec();
    let mut buffer = vec![0];
    buffer.extend((payload.len() as u32).to_be_bytes());
    buffer.extend(payload);
    Body::from(buffer)
}

async fn read_review(response: Response) -> wire::Review {
    assert_eq!(response.status(), StatusCode::OK);
    let response = to_bytes(response.into_body(), RESPONSE_LIMIT)
        .await
        .unwrap();
    assert_eq!(response[0], 0);
    let length = u32::from_be_bytes(response[1..5].try_into().unwrap()) as usize;
    wire::Review::decode(&response[5..5 + length]).unwrap()
}

#[tokio::test]
async fn requires_the_session_and_rejects_foreign_host_and_origin() {
    let (router, session, opened) = test_router();
    for path in [INITIAL, ANALYZE, DEMO] {
        for token in [None, Some("Bearer wrong-token")] {
            let mut request = Request::post(path)
                .header("host", AUTHORITY)
                .header("origin", ORIGIN)
                .header("content-type", "application/grpc-web+proto");
            if let Some(token) = token {
                request = request.header("authorization", token);
            }
            let response = router
                .clone()
                .oneshot(request.body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
        }
    }
    for (request, status) in [
        (
            Request::get("/").header("host", "foreign.example.invalid"),
            StatusCode::FORBIDDEN,
        ),
        (
            authorized(INITIAL, &session).header("origin", "http://127.0.0.1:41235"),
            StatusCode::FORBIDDEN,
        ),
        (
            authorized(INITIAL, &session).header("authorization", "Bearer duplicate"),
            StatusCode::UNAUTHORIZED,
        ),
    ] {
        let response = router
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), status);
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(5), opened.notified())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn unsupported_rpc_package_is_unavailable_even_with_a_valid_session() {
    let (router, session, _) = test_router();
    for path in [
        "/other.v1.Analysis/Initial",
        "/other.v1.Analysis/Analyze",
        "/other.v1.Analysis/Demo",
    ] {
        let response = router
            .clone()
            .oneshot(
                authorized(path, &session)
                    .header("origin", ORIGIN)
                    .body(frame(wire::InitialRequest {}))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED, "{path}");
    }
}

#[tokio::test]
async fn serves_embedded_assets_with_browser_security_headers() {
    let (router, _, _) = test_router();
    let response = router
        .oneshot(
            Request::get("/")
                .header("host", AUTHORITY)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    let csp = response.headers()["content-security-policy"]
        .to_str()
        .unwrap();
    assert!(csp.contains("script-src 'self'"));
    assert!(csp.contains("frame-ancestors 'none'"));
    let html = to_bytes(response.into_body(), 32 * 1024).await.unwrap();
    let html = std::str::from_utf8(&html).unwrap();
    assert!(html.contains("/assets/"));
    assert!(html.contains("<title>ZORKI</title>"));
}

#[tokio::test]
async fn boots_with_demo_and_uploads_project_the_core_report() {
    let (router, session, opened) = test_router();
    let response = router
        .clone()
        .oneshot(
            authorized(INITIAL, &session)
                .header("origin", ORIGIN)
                .body(frame(wire::InitialRequest {}))
                .unwrap(),
        )
        .await
        .unwrap();
    let initial = read_review(response).await;
    assert_eq!(
        initial,
        projection::project(&crate::demo_report().unwrap(), true)
    );
    tokio::time::timeout(Duration::from_millis(100), opened.notified())
        .await
        .unwrap();

    let old = include_bytes!("../../tests/fixtures/browser/before.toml");
    let new = include_bytes!("../../tests/fixtures/browser/after.toml");
    let response = router
        .oneshot(
            authorized(ANALYZE, &session)
                .header("origin", ORIGIN)
                .body(frame(wire::AnalyzeRequest {
                    before: Some(upload("private-directory/before.toml", old)),
                    current: Some(upload("after.toml", new)),
                    ..Default::default()
                }))
                .unwrap(),
        )
        .await
        .unwrap();
    let result = read_review(response).await;
    let baseline = diff(
        Source::new(Format::CodexToml, "before.toml", old),
        Source::new(Format::CodexToml, "after.toml", new),
    )
    .unwrap();
    assert_eq!(result, projection::project(&baseline, false));
    assert_eq!(result.changes.len(), 16);
    assert_eq!(result.current.unwrap().rule_count, 129);
    let tracker = result
        .servers
        .iter()
        .find(|server| server.name == "tracker")
        .unwrap();
    let update = tracker
        .tools
        .iter()
        .find(|tool| tool.name == "issues.update")
        .unwrap();
    assert_eq!(update.allow_delta(), wire::MembershipDelta::Added);
    let bytes = baseline.before().unwrap().label.as_str();
    assert_eq!(bytes, "before.toml");
}

#[tokio::test]
async fn discovery_keeps_source_identity_coverage_and_diagnostics_in_the_wire_report() {
    use crate::discovery::{LocalError, LocalSource};

    let codex = scan(Source::new(
        Format::CodexToml,
        "~/.codex/config.toml",
        b"[mcp_servers.shared]\ncommand = 'synthetic_command_secret'\nenabled_tools = ['items.read']",
    ));
    let cursor = scan(Source::new(
        Format::CursorJson,
        "~/.cursor/mcp.json",
        br#"{"outside":{"secret":"synthetic_secret"},"mcpServers":{"shared":{"url":"https://example.invalid"}}}"#,
    ));
    let location = "~/.claude.json";
    let invalid = scan(Source::new(
        Format::ClaudeCodeJson,
        location,
        br#"{"projects":"synthetic_project_secret"#,
    ));
    let projected = projection::local(&[
        LocalSource {
            format: Format::CodexToml,
            location: "~/.codex/config.toml",
            result: codex.map_err(LocalError::Invalid),
        },
        LocalSource {
            format: Format::CursorJson,
            location: "~/.cursor/mcp.json",
            result: cursor.map_err(LocalError::Invalid),
        },
        LocalSource {
            format: Format::ClaudeCodeJson,
            location,
            result: invalid.map_err(LocalError::Invalid),
        },
    ]);
    let session = Arc::new(Session::new(AUTHORITY.into()).unwrap());
    let router = routes(session.clone(), projected, Arc::new(Notify::new()));
    let response = router
        .clone()
        .oneshot(
            authorized(INITIAL, &session)
                .body(frame(wire::InitialRequest {}))
                .unwrap(),
        )
        .await
        .unwrap();
    let review = read_review(response).await;
    assert!(review.before.is_none() && review.current.is_none());
    assert!(review.changes.is_empty());
    assert!(!format!("{review:?}").contains("_secret"));
    let sources = review.discovery.unwrap().sources;
    assert_eq!(sources.len(), 3);
    assert_eq!(sources[0].assistant, "Codex");
    assert_eq!(sources[0].servers[0].tools[0].name, "items.read");
    assert_eq!(sources[1].assistant, "Cursor");
    assert_eq!(sources[1].servers[0].name, "shared");
    assert!(sources[1].source.as_ref().unwrap().other_top_level_settings);
    assert!(
        sources[1].servers[0]
            .current
            .as_ref()
            .unwrap()
            .default_enabled
            .is_none()
    );
    assert_eq!(
        sources[2].status(),
        wire::SourceStatus::InvalidConfiguration
    );
    assert!(sources[2].diagnostic.contains("invalid JSON"));

    let response = router
        .oneshot(
            authorized(DEMO, &session)
                .body(frame(wire::DemoRequest {}))
                .unwrap(),
        )
        .await
        .unwrap();
    let demo = read_review(response).await;
    assert!(demo.demo);
    assert!(demo.discovery.is_none());
    assert_eq!(demo.changes.len(), 1);
}
#[test]
fn validates_each_file_and_never_returns_raw_values() {
    let error = analyze_files(wire::AnalyzeRequest {
        before: None,
        current: Some(upload("current.toml", &vec![b' '; MAX_INPUT_BYTES + 1])),
        ..Default::default()
    })
    .unwrap_err();
    assert!(error.message().contains("exceeds"));

    let error = analyze_files(wire::AnalyzeRequest {
        before: Some(upload("before.toml", b"[mcp_servers]")),
        current: Some(upload("private/current.toml", b"url = \"synthetic_secret")),
        ..Default::default()
    })
    .unwrap_err();
    assert_eq!(error.code(), tonic::Code::InvalidArgument);
    assert!(error.message().contains("after source"));
    assert!(!error.message().contains("synthetic_secret"));
    assert!(!error.message().contains("private/"));

    let review = analyze_files(wire::AnalyzeRequest {
        before: None,
        current: Some(upload(
            "current.toml",
            b"[mcp_servers.\"sample.a\"]\ncommand = \"synthetic_secret\"",
        )),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(review.servers[0].setting_key, "mcp_servers.\"sample.a\"");
    assert!(!format!("{review:?}").contains("synthetic_secret"));
}

#[test]
fn selected_json_uses_the_same_format_rules_as_the_cli() {
    let contents = br#"{"mcpServers":{"docs":{"type":"sse","url":"https://example.invalid/synthetic_endpoint"}}}"#;
    for (filename, format, assistant, transport) in [
        ("mcp.json", "", "Cursor", wire::Transport::Remote),
        (".claude.json", "", "Claude Code", wire::Transport::Sse),
        (
            "current.json",
            "claude-code",
            "Claude Code",
            wire::Transport::Sse,
        ),
    ] {
        let review = analyze_files(wire::AnalyzeRequest {
            current: Some(upload(filename, contents)),
            before: None,
            format: format.into(),
        })
        .unwrap();
        let source = review.current.as_ref().unwrap();
        assert_eq!(source.assistant, assistant);
        assert_eq!(source.section, "mcpServers");
        assert!(!source.supports_tool_rules);
        assert_eq!(review.servers[0].setting_key, "mcpServers[\"docs\"]");
        assert_eq!(
            review.servers[0].current.as_ref().unwrap().transport,
            transport as i32
        );
        assert!(!format!("{review:?}").contains("synthetic_endpoint"));
        assert!(
            review
                .formats
                .iter()
                .any(|format| format.assistant == assistant)
        );
    }
    let error = analyze_files(wire::AnalyzeRequest {
        current: Some(upload("private/unrecognized.json", contents)),
        ..Default::default()
    })
    .unwrap_err();
    assert!(error.message().contains("Select a format explicitly"));
    assert!(!error.message().contains("private"));
}

#[tokio::test]
async fn rejects_an_oversized_http_body_before_analysis() {
    let (router, session, _) = test_router();
    let response = router
        .oneshot(
            authorized(ANALYZE, &session)
                .header("content-length", REQUEST_LIMIT + 6)
                .body(Body::from(vec![0; REQUEST_LIMIT + 6]))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

#[test]
fn claude_code_transport_diff_projects_the_type_key_on_both_sides() {
    let before = br#"{"mcpServers":{"docs":{"type":"sse","url":"https://example.invalid/synthetic_endpoint"}}}"#;
    let after = br#"{"mcpServers":{"docs":{"type":"http","url":"https://example.invalid/synthetic_endpoint"}}}"#;
    let review = analyze_files(wire::AnalyzeRequest {
        before: Some(upload("before.json", before)),
        current: Some(upload("after.json", after)),
        format: "claude-code".into(),
    })
    .unwrap();
    assert_eq!(review.changes.len(), 1);
    assert_eq!(
        review.changes[0].kind,
        wire::ChangeKind::TransportChanged as i32
    );
    let server = &review.servers[0];
    for (side, transport) in [
        (server.before.as_ref().unwrap(), wire::Transport::Sse),
        (
            server.current.as_ref().unwrap(),
            wire::Transport::StreamableHttp,
        ),
    ] {
        assert_eq!(side.transport_keys, ["type"]);
        assert_eq!(side.transport, transport as i32);
    }
    assert!(!format!("{review:?}").contains("synthetic_endpoint"));
}

#[test]
#[cfg(unix)]
fn upload_label_sanitization_does_not_select_a_format() {
    let file = upload(r"backup\mcp.json", br#"{"mcpServers":{}}"#);
    let error = analyze_files(wire::AnalyzeRequest {
        current: Some(file.clone()),
        ..Default::default()
    })
    .unwrap_err();
    assert!(error.message().contains("Select a format explicitly"));
    assert!(!error.message().contains("backup"));

    let report = analyze_files(wire::AnalyzeRequest {
        current: Some(file),
        format: "cursor".into(),
        ..Default::default()
    })
    .unwrap();
    let source = report.current.unwrap();
    assert_eq!(source.filename, "mcp.json");
    assert_eq!(source.assistant, "Cursor");
}

#[tokio::test]
async fn startup_timeout_falls_back_and_releases_the_port() {
    let report = crate::demo_report().unwrap();
    let (address, bound) = tokio::sync::oneshot::channel();
    let opened = serve(
        projection::project(&report, true),
        move |url| {
            let origin = url.split_once("/#").unwrap().0;
            address.send(origin.replace("http://", "")).unwrap();
            true
        },
        std::future::pending(),
        Duration::from_millis(100),
    )
    .await
    .unwrap();

    assert!(!opened);
    let authority = bound.await.unwrap();
    assert!(tokio::net::TcpStream::connect(authority).await.is_err());
}
