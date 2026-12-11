//! POST /api/v1/chat/completions: other apps in OpenAI format, routed to
//! OpenAI-compatible providers only (no translation needed).

use std::sync::Arc;
use std::time::Instant;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::{json, Value};

use super::app::App;
use super::origin::Origin;
use super::response::{self, Failure};
use super::{forward, limits, pipe, record, routing};
use crate::classify::Tier;
use crate::config::Kind;

fn last_text(b: &Value) -> String {
    b.get("messages")
        .and_then(Value::as_array)
        .and_then(|m| m.last())
        .and_then(|m| m.get("content"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

pub async fn handle(State(app): State<Arc<App>>, headers: HeaderMap, body: Bytes) -> Response {
    let cfg = app.config();
    let origin = Origin::External;
    let Ok(mut b) = serde_json::from_slice::<Value>(&body) else {
        return response::error(StatusCode::BAD_REQUEST, "invalid_request_error", "body must be JSON");
    };
    let model = b.get("model").and_then(Value::as_str).unwrap_or("").to_string();
    let tier = routing::tier_alias(&model, || last_text(&b)).unwrap_or_else(|| Tier::from_model(&model));
    let cands: Vec<_> = routing::candidates(&cfg, &app.store, &origin, &model, tier, "api")
        .into_iter()
        .filter(|c| c.provider.kind == Kind::Openai)
        .collect();
    if cands.is_empty() {
        return response::all_limited(&app.store, &cfg);
    }
    if b.get("stream").and_then(Value::as_bool) == Some(true) && b.get("stream_options").is_none() {
        b["stream_options"] = json!({"include_usage": true});
    }

    let mut last: Option<Failure> = None;
    for c in cands {
        // A failure above may have cooled this key too (its whole provider).
        if !routing::available(&app.store, &c.provider, &c.account) {
            continue;
        }
        let started = Instant::now();
        let target = c.model.clone().unwrap_or_else(|| model.clone());
        b["model"] = json!(target);
        let Ok(hdrs) = forward::headers(&app, &c, &headers) else { continue };
        let url = forward::join_url(&c.provider.base_url, "/v1/chat/completions");
        let resp = match app.client.post(url).headers(hdrs).body(b.to_string()).send().await {
            Ok(r) => r,
            Err(e) => {
                limits::on_unreachable(&app.store, &c);
                last = Some(Failure::unreachable(&e));
                continue;
            }
        };
        let status = resp.status();
        limits::observe(&app.store, &c, resp.headers());
        let row = record::usage_row(&c, &target, status.as_u16(), &origin, started);
        if !status.is_success() {
            let rh = resp.headers().clone();
            let failure = Failure { status, headers: rh, body: resp.bytes().await.unwrap_or_default() };
            let _ = app.store.record(&row);
            if limits::on_failure(&app.store, &c, status, &failure.headers, &failure.body) {
                last = Some(failure);
                continue;
            }
            return failure.into_response();
        }
        limits::on_success(&app.store, &c);
        return pipe::openai(resp, record::Recorder::new(&app.store, row));
    }
    last.map(Failure::into_response).unwrap_or_else(|| response::all_limited(&app.store, &cfg))
}
