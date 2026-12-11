//! Every other path Claude Code calls (count_tokens, models, ...): forwarded
//! unchanged to the subscription provider, with the same credential rule as
//! /v1/messages. /api/oauth/usage keeps Claude Code's own login.

use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use serde_json::json;

use super::app::App;
use super::{forward, offline};
use super::origin::{self, Origin};
use super::response;
use super::routing::{self, Candidate};
use crate::config::{Config, Kind};

/// Claude Code's /usage endpoint.
const USAGE_PATH: &str = "/api/oauth/usage";

/// The pool account a non-message call should use (active first, limited skipped).
fn target(app: &App, cfg: &Config, caller: &str) -> Option<Candidate> {
    let mut sub = cfg.clone();
    sub.providers.retain(|p| p.subscription && p.kind == Kind::Anthropic);
    sub.routing = Default::default();
    routing::candidates(&sub, &app.store, &Origin::ClaudeCode, "", crate::classify::Tier::Medium, caller).into_iter().next()
}

pub async fn handle(State(app): State<Arc<App>>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let cfg = app.config();
    if let Err(r) = origin::claude_code(&cfg, &headers) {
        return r;
    }
    let caller = origin::caller_label(&headers);
    // /usage stays Claude Code's own: asked with its own login, untouched.
    let own = (uri.path() == USAGE_PATH)
        .then(|| cfg.providers.iter().find(|p| p.subscription))
        .flatten()
        .map(|p| Candidate { provider: p.clone(), key: None, account: caller.clone(), model: None });
    let Some(c) = own.or_else(|| target(&app, &cfg, &caller)) else {
        if uri.path().ends_with("/count_tokens") {
            // No Anthropic upstream usable: a rough estimate keeps Claude Code going.
            return axum::Json(json!({"input_tokens": body.len() / 4})).into_response();
        }
        return response::all_limited(&app.store, &cfg);
    };
    let hdrs = match forward::headers(&app, &c, &headers) {
        Ok(h) => h,
        Err(e) => return response::error(StatusCode::BAD_GATEWAY, "api_error", &format!("llmx: {e:#}")),
    };
    let url = forward::join_url(&c.provider.base_url, uri.path_and_query().map(|x| x.as_str()).unwrap_or("/"));
    let m = reqwest::Method::from_bytes(method.as_str().as_bytes()).unwrap_or(reqwest::Method::GET);
    if app.config().server.log_headers {
        eprintln!("llmx: passthrough {} {} via {}/{}", method, uri.path(), c.provider.name, c.account);
    }
    let mut hold = offline::Hold::new(cfg.server.offline_wait_secs, format!("passthrough {}", uri.path()));
    let send = loop {
        let req = app.client().request(m.clone(), &url).headers(hdrs.clone()).body(body.clone());
        match offline::send(req, app.reset_signal()).await {
            Err(offline::SendError::Network(e)) if hold.wait(&e).await => continue,
            Err(offline::SendError::Network(e)) => break Err(e),
            Err(offline::SendError::Other(e)) => break Err(e.to_string()),
            Ok(r) => break Ok(r),
        }
    };
    hold.resumed();
    match send {
        Ok(resp) => {
            let status = resp.status();
            let rh = resp.headers().clone();
            let mut r = Response::new(Body::from_stream(resp.bytes_stream()));
            *r.status_mut() = status;
            forward::copy_response_headers(&rh, r.headers_mut());
            r
        }
        Err(e) => response::error(StatusCode::BAD_GATEWAY, "api_error", &format!("llmx: upstream unreachable: {e}")),
    }
}
