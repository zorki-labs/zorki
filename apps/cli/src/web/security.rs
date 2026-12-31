use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Request, State};
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use subtle::ConstantTimeEq;

pub(super) struct Session {
    authority: String,
    origin: String,
    token: String,
}

impl Session {
    pub(super) fn new(authority: String) -> Result<Self, getrandom::Error> {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes)?;
        let token = bytes
            .iter()
            .flat_map(|byte| {
                const HEX: &[u8] = b"0123456789abcdef";
                [
                    char::from(HEX[usize::from(byte >> 4)]),
                    char::from(HEX[usize::from(byte & 15)]),
                ]
            })
            .collect();

        Ok(Self {
            origin: format!("http://{authority}"),
            authority,
            token,
        })
    }

    pub(super) fn origin(&self) -> &str {
        &self.origin
    }

    pub(super) fn browser_url(&self) -> String {
        format!("{}/#session={}", self.origin, self.token)
    }

    fn validate(&self, request: &Request) -> Result<(), StatusCode> {
        let headers = request.headers();
        let host = headers.get(header::HOST).map(HeaderValue::as_bytes);
        let authority = request
            .uri()
            .authority()
            .map(|value| value.as_str().as_bytes());
        let expected = self.authority.as_bytes();
        if (host.is_none() && authority.is_none())
            || host.is_some_and(|host| host != expected)
            || authority.is_some_and(|authority| authority != expected)
            || headers.get_all(header::HOST).iter().count() > 1
        {
            return Err(StatusCode::FORBIDDEN);
        }

        if headers.get_all(header::ORIGIN).iter().count() > 1
            || headers
                .get(header::ORIGIN)
                .is_some_and(|value| value.as_bytes() != self.origin.as_bytes())
            || headers
                .get("sec-fetch-site")
                .is_some_and(|value| !matches!(value.as_bytes(), b"same-origin" | b"none"))
        {
            return Err(StatusCode::FORBIDDEN);
        }

        if request.uri().path().starts_with("/zorki.v1.") {
            if headers.get_all(header::AUTHORIZATION).iter().count() != 1 {
                return Err(StatusCode::UNAUTHORIZED);
            }
            let supplied = headers
                .get(header::AUTHORIZATION)
                .and_then(|value| value.as_bytes().strip_prefix(b"Bearer "))
                .ok_or(StatusCode::UNAUTHORIZED)?;
            if !bool::from(supplied.ct_eq(self.token.as_bytes())) {
                return Err(StatusCode::UNAUTHORIZED);
            }
        }
        Ok(())
    }
}

pub(super) async fn guard(
    State(session): State<Arc<Session>>,
    request: Request,
    next: Next,
) -> Response {
    let response = match session.validate(&request) {
        Ok(()) => tokio::time::timeout(Duration::from_secs(15), next.run(request))
            .await
            .unwrap_or_else(|_| StatusCode::REQUEST_TIMEOUT.into_response()),
        Err(status) => status.into_response(),
    };
    headers(response)
}

fn headers(mut response: Response) -> Response {
    let headers = response.headers_mut();
    for (name, value) in [
        ("cache-control", "no-store"),
        ("referrer-policy", "no-referrer"),
        ("x-content-type-options", "nosniff"),
        ("cross-origin-resource-policy", "same-origin"),
        (
            "content-security-policy",
            "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self'; img-src 'self' data:; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ),
    ] {
        headers.insert(
            HeaderName::from_static(name),
            HeaderValue::from_static(value),
        );
    }
    response
}
