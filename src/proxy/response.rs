//! Responses llmx makes itself, in the Anthropic error shape Claude Code
//! understands.

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::json;

use super::forward::copy_response_headers;
use crate::config::Config;
use crate::store::{self, Store};
use crate::util::fmt;

pub fn error(status: StatusCode, kind: &str, msg: &str) -> Response {
    let body = json!({"type": "error", "error": {"type": kind, "message": msg}});
    (status, [("content-type", "application/json")], body.to_string()).into_response()
}

/// An upstream answer kept aside while other candidates are tried; returned
/// as is when none succeeds.
pub struct Failure {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl Failure {
    pub fn unreachable(e: impl std::fmt::Display) -> Self {
        Failure {
            status: StatusCode::BAD_GATEWAY,
            headers: HeaderMap::new(),
            body: Bytes::from(json!({"type":"error","error":{"type":"api_error","message":format!("llmx: upstream unreachable: {e}")}}).to_string()),
        }
    }
    /// The body as text, for logs.
    pub fn message(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    pub fn into_response(self) -> Response {
        let mut r = Response::new(Body::from(self.body));
        *r.status_mut() = self.status;
        copy_response_headers(&self.headers, r.headers_mut());
        r
    }
}

/// 429 when no account / key is usable, saying when the next one frees up.
pub fn all_limited(store: &Store, cfg: &Config) -> Response {
    let soon = store.cooldowns().unwrap_or_default().into_iter().map(|c| c.until).min();
    let mut msg = String::from("llmx: every account and fallback is limited or cooling down.");
    if let Some(t) = soon {
        msg.push_str(&format!(" Next one frees up at {}.", fmt::when(t)));
    }
    if ["easy", "medium", "hard"].iter().all(|t| cfg.chain(t).is_empty()) {
        msg.push_str(" Add a fallback: `llmx route set medium <provider>/<model>`.");
    }
    let mut r = error(StatusCode::TOO_MANY_REQUESTS, "rate_limit_error", &msg);
    if let Some(t) = soon {
        if let Ok(v) = HeaderValue::from_str(&(t - store::now()).max(1).to_string()) {
            r.headers_mut().insert("retry-after", v);
        }
    }
    r
}
