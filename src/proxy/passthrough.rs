//! Every other path Claude Code calls (count_tokens, models, oauth usage,
//! ...): forwarded unchanged to the subscription provider, with the same
//! credential rule as /v1/messages.

use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use serde_json::{json, Value};

use super::app::App;
use super::{forward, usage};
use super::origin::{self, Origin};
use super::response;
use super::routing::{self, Candidate};
use crate::config::{Config, Kind, Provider};

/// The provider account a non-message call should use.
fn target(app: &App, cfg: &Config, origin: &Origin, caller: &str) -> Option<Candidate> {
    let pool: Vec<&Provider> = cfg
        .providers
        .iter()
        .filter(|p| p.kind == Kind::Anthropic)
        .filter(|p| match origin {
            Origin::ClaudeCode => p.subscription,
            Origin::External(_) => p.external && !p.subscription,
        })
        .collect();
    // Reuse the routing order (active first, skip limited) on these providers only.
    let mut sub = cfg.clone();
    sub.providers = pool.into_iter().cloned().collect();
    sub.routing = Default::default();
    routing::candidates(&sub, &app.store, origin, "", crate::classify::Tier::Medium, caller).into_iter().next()
}

pub async fn handle(State(app): State<Arc<App>>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let cfg = app.config();
    let origin = match origin::classify(&cfg, &headers) {
        Ok(o) => o,
        Err(r) => return r,
    };
    let Some(c) = target(&app, &cfg, &origin, &origin::caller_label(&headers)) else {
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
    let send = app.client.request(m, url).headers(hdrs).body(body).send().await;
    if uri.path() == usage::PATH && c.key.is_some() {
        // /usage must show the active pool account, whatever the token's scope.
        match send {
            Ok(resp) if resp.status().is_success() => return buffered(resp).await,
            _ => {
                if let Some(r) = usage::synthesized(&app.store, &c) {
                    return r;
                }
                return response::error(StatusCode::NOT_FOUND, "not_found_error", "llmx: no usage seen yet for this account; send one message first");
            }
        }
    }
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

/// GET /v1/models: llmx's routes for external apps; upstream list for Claude Code.
pub async fn models(state: State<Arc<App>>, headers: HeaderMap, uri: Uri, body: Bytes) -> Response {
    let cfg = state.0.config();
    match origin::classify(&cfg, &headers) {
        Ok(Origin::External(_)) => {
            let mut ids: Vec<String> = ["llmx/auto", "llmx/easy", "llmx/medium", "llmx/hard"].map(String::from).to_vec();
            for t in cfg.routing.easy.iter().chain(&cfg.routing.medium).chain(&cfg.routing.hard) {
                if !ids.contains(t) {
                    ids.push(t.clone());
                }
            }
            let data: Vec<Value> = ids.iter().map(|id| json!({"id": id, "object": "model", "owned_by": "llmx"})).collect();
            axum::Json(json!({"object": "list", "data": data})).into_response()
        }
        Ok(Origin::ClaudeCode) => handle(state, Method::GET, uri, headers, body).await,
        Err(r) => r,
    }
}

async fn buffered(resp: reqwest::Response) -> Response {
    let status = resp.status();
    let rh = resp.headers().clone();
    let mut r = Response::new(Body::from(resp.bytes().await.unwrap_or_default()));
    *r.status_mut() = status;
    forward::copy_response_headers(&rh, r.headers_mut());
    r
}
