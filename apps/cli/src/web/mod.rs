mod projection;
mod security;

use std::future::IntoFuture;
use std::path::Path;
use std::pin::pin;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{StatusCode, Uri, header};
use axum::middleware::from_fn_with_state;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use rust_embed::RustEmbed;
use tokio::net::TcpListener;
use tokio::sync::{Notify, Semaphore};
use tonic::{Request, Status};
use tower_http::limit::RequestBodyLimitLayer;
use zorki_core::MAX_INPUT_BYTES;
use zorki_core::mcp::{Format, Source, diff, scan};

use crate::Run;
use crate::discovery::{file_format, parse_format};

mod wire {
    tonic::include_proto!("zorki.v1");
}

use security::Session;
use wire::analysis_server::{Analysis, AnalysisServer};

const BOOT_TIMEOUT: Duration = Duration::from_secs(5);
const REQUEST_LIMIT: usize = 2 * MAX_INPUT_BYTES + 4096;
const RESPONSE_LIMIT: usize = 32 * MAX_INPUT_BYTES;

#[derive(RustEmbed)]
#[folder = "../web/dist/"]
struct Assets;

#[derive(Clone)]
struct AnalysisService {
    initial: Arc<wire::Review>,
    opened: Arc<Notify>,
    analysis_slot: Arc<Semaphore>,
}

#[tonic::async_trait]
impl Analysis for AnalysisService {
    async fn initial(
        &self,
        _: Request<wire::InitialRequest>,
    ) -> Result<tonic::Response<wire::Review>, Status> {
        self.opened.notify_one();
        Ok(tonic::Response::new((*self.initial).clone()))
    }

    async fn analyze(
        &self,
        request: Request<wire::AnalyzeRequest>,
    ) -> Result<tonic::Response<wire::Review>, Status> {
        let permit = self
            .analysis_slot
            .clone()
            .try_acquire_owned()
            .map_err(|_| Status::resource_exhausted("Analysis is already running."))?;
        let request = request.into_inner();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            analyze_files(request)
        })
        .await
        .map_err(|_| Status::internal("Analysis could not finish."))?
        .map(tonic::Response::new)
    }

    async fn demo(
        &self,
        _: Request<wire::DemoRequest>,
    ) -> Result<tonic::Response<wire::Review>, Status> {
        let report = crate::demo_report().map_err(|_| Status::internal("Demo unavailable."))?;
        Ok(tonic::Response::new(projection::project(&report, true)))
    }
}

fn analyze_files(request: wire::AnalyzeRequest) -> Result<wire::Review, Status> {
    let current = request
        .current
        .ok_or_else(|| Status::invalid_argument("Choose a configuration file."))?;
    let format = if request.format.is_empty() {
        None
    } else {
        Some(parse_format(&request.format).map_err(Status::invalid_argument)?)
    };
    let current_name = label(&current.filename);
    let current = file_source(&current, &current_name, format)?;
    let result = if let Some(before) = request.before {
        let before_name = label(&before.filename);
        diff(file_source(&before, &before_name, format)?, current)
    } else {
        scan(current)
    };
    result
        .map(|report| projection::project(&report, false))
        .map_err(|error| Status::invalid_argument(error.to_string()))
}

fn file_source<'a>(
    file: &'a wire::InputFile,
    label: &'a str,
    explicit: Option<Format>,
) -> Result<Source<'a>, Status> {
    let format =
        file_format(Path::new(&file.filename), explicit).map_err(Status::invalid_argument)?;
    Ok(Source::new(format, label, &file.contents))
}

fn basename(filename: &str) -> &str {
    filename.rsplit(['/', '\\']).next().unwrap_or_default()
}

fn label(filename: &str) -> String {
    let name = basename(filename);
    let name = if name.is_empty() {
        "selected file"
    } else {
        name
    };
    name.chars()
        .take(255)
        .map(|character| {
            if character.is_control() {
                '�'
            } else {
                character
            }
        })
        .collect()
}

fn routes(session: Arc<Session>, initial: wire::Review, opened: Arc<Notify>) -> Router {
    let service = AnalysisServer::new(AnalysisService {
        initial: Arc::new(initial),
        opened,
        analysis_slot: Arc::new(Semaphore::new(1)),
    })
    .max_decoding_message_size(REQUEST_LIMIT)
    .max_encoding_message_size(RESPONSE_LIMIT);

    let api = tonic::service::Routes::new(service)
        .into_axum_router()
        .layer(tonic_web::GrpcWebLayer::new())
        .layer(RequestBodyLimitLayer::new(REQUEST_LIMIT + 5));

    Router::new()
        .merge(api)
        .fallback(get(asset))
        .layer(from_fn_with_state(session, security::guard))
}

async fn asset(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    let Some(file) = Assets::get(path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let content_type = match path.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("woff2") => "font/woff2",
        Some("md" | "txt") => "text/plain; charset=utf-8",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    };
    (
        [(header::CONTENT_TYPE, content_type)],
        Body::from(file.data),
    )
        .into_response()
}

pub(crate) fn show(run: &Run) -> bool {
    if !graphical_session() {
        return false;
    }
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return false;
    };
    runtime.block_on(async {
        serve(
            projection::initial(run),
            launch_browser,
            tokio::signal::ctrl_c(),
            BOOT_TIMEOUT,
        )
        .await
        .unwrap_or(false)
    })
}

fn graphical_session() -> bool {
    #[cfg(target_os = "linux")]
    let has_display = ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .any(|key| std::env::var_os(key).is_some_and(|value| !value.is_empty()));
    #[cfg(not(target_os = "linux"))]
    let has_display = true;

    has_display && std::env::var_os("SSH_TTY").is_none()
}

fn launch_browser(url: String) -> bool {
    open::commands(url).into_iter().any(|mut command| {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    })
}

async fn serve(
    initial: wire::Review,
    launch: impl FnOnce(String) -> bool + Send + 'static,
    shutdown: impl Future<Output = std::io::Result<()>>,
    boot_timeout: Duration,
) -> Result<bool, Box<dyn std::error::Error>> {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
    let session = Arc::new(
        Session::new(listener.local_addr()?.to_string())
            .map_err(|_| std::io::Error::other("could not initialize the session"))?,
    );
    let opened = Arc::new(Notify::new());
    let app = routes(session.clone(), initial, opened.clone());
    let mut service = pin!(axum::serve(listener, app).into_future());
    let mut shutdown = pin!(shutdown);

    // Launch asynchronously so the session deadline covers a stalled launcher.
    let url = session.browser_url();
    let (result, launched) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("browser-launch".into())
        .spawn(move || {
            let _ = result.send(launch(url));
        })?;
    eprintln!(
        "Zorki listening on {}. Press Ctrl+C to stop.",
        session.origin()
    );
    let ready = async {
        tokio::select! {
            result = launched => {
                if !matches!(result, Ok(true)) {
                    return false;
                }
                opened.notified().await;
            }
            _ = opened.notified() => {}
        }
        true
    };
    tokio::select! {
        result = &mut service => result?,
        result = &mut shutdown => {
            result?;
            return Ok(true);
        }
        result = tokio::time::timeout(boot_timeout, ready) => {
            if !matches!(result, Ok(true)) {
                return Ok(false);
            }
        }
    }

    tokio::select! {
        result = &mut shutdown => result?,
        result = &mut service => result?,
    }
    Ok(true)
}

#[cfg(test)]
mod tests;
