//! POST /v1/messages: Claude Code (and external apps in Anthropic format).

use std::sync::Arc;
use std::time::Instant;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use serde_json::{json, Value};

use super::app::App;
use super::response::{self, Failure};
use super::routing::{self, Candidate};
use super::{forward, limits, origin, pipe, record};
use crate::config::Kind;
use crate::store::keys;
use crate::translate;

pub async fn handle(State(app): State<Arc<App>>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    if method != Method::POST {
        return response::error(StatusCode::METHOD_NOT_ALLOWED, "invalid_request_error", "POST only");
    }
    let cfg = app.config();
    let origin = match origin::classify(&cfg, &headers) {
        Ok(o) => o,
        Err(r) => return r,
    };
    let json_body = serde_json::from_slice::<Value>(&body).ok();
    let model = json_body.as_ref().and_then(|b| b.get("model")).and_then(Value::as_str).unwrap_or("").to_string();
    let session = headers.get("x-claude-code-session-id").and_then(|v| v.to_str().ok());
    let tier = routing::tier_alias(&model, || json_body.as_ref().map(last_user_text).unwrap_or_default())
        .unwrap_or_else(|| routing::pick_tier(&cfg, &app.store, &model, session));
    let caller = origin::caller_label(&headers);
    let cands = routing::candidates(&cfg, &app.store, &origin, &model, tier, &caller);
    if cfg.server.log_headers {
        let names: Vec<&str> = headers.keys().map(|k| k.as_str()).collect();
        eprintln!("llmx: {} {} model={model} tier={} headers={names:?}", origin.label(), uri.path(), tier.as_str());
    }
    if cands.is_empty() {
        return response::all_limited(&app.store, &cfg);
    }
    let path = uri.path_and_query().map(|x| x.as_str()).unwrap_or("/v1/messages").to_string();
    let ctx = Ctx { app: &app, origin: &origin, headers: &headers, body: &body, json: json_body.as_ref(), model: &model, path: &path };

    let mut last: Option<Failure> = None;
    for c in cands {
        match ctx.try_candidate(&c).await {
            Attempt::Done(r) => return r,
            Attempt::Next(f) => last = f.or(last),
        }
    }
    last.map(Failure::into_response).unwrap_or_else(|| response::all_limited(&app.store, &cfg))
}

enum Attempt {
    Done(Response),
    Next(Option<Failure>),
}

struct Ctx<'a> {
    app: &'a App,
    origin: &'a origin::Origin,
    headers: &'a HeaderMap,
    body: &'a Bytes,
    json: Option<&'a Value>,
    model: &'a str,
    path: &'a str,
}

impl Ctx<'_> {
    /// URL and body for one candidate: untouched for Anthropic unless a
    /// fallback chain names another model; translated for OpenAI.
    fn request_for(&self, c: &Candidate, target_model: &str) -> Option<(String, Bytes)> {
        match c.provider.kind {
            Kind::Anthropic => {
                let payload = match (&c.model, self.json) {
                    (Some(m), Some(b)) => {
                        let mut b = b.clone();
                        b["model"] = json!(m);
                        Bytes::from(b.to_string())
                    }
                    _ => self.body.clone(),
                };
                Some((forward::join_url(&c.provider.base_url, self.path), payload))
            }
            Kind::Openai => {
                let b = self.json?;
                let url = forward::join_url(&c.provider.base_url, "/v1/chat/completions");
                Some((url, Bytes::from(translate::request_to_openai(b, target_model).to_string())))
            }
        }
    }

    async fn try_candidate(&self, c: &Candidate) -> Attempt {
        let started = Instant::now();
        let store = &self.app.store;
        let target_model = c.model.clone().unwrap_or_else(|| self.model.to_string());
        let hdrs = match forward::headers(self.app, c, self.headers) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("llmx: skip {}/{}: {e:#}", c.provider.name, c.account);
                return Attempt::Next(None);
            }
        };
        let Some((url, payload)) = self.request_for(c, &target_model) else { return Attempt::Next(None) };
        let resp = match self.app.client.post(&url).headers(hdrs).body(payload).send().await {
            Ok(r) => r,
            Err(e) => {
                eprintln!("llmx: {}/{} unreachable: {e}", c.provider.name, c.account);
                let _ = store.set_cooldown(&c.provider.name, &c.account, crate::store::now() + 15, "unreachable");
                return Attempt::Next(Some(Failure::unreachable(&e)));
            }
        };
        let status = resp.status();
        let rh = resp.headers().clone();
        if c.provider.kind == Kind::Anthropic {
            limits::observe(store, c, &rh);
        }
        let row = record::usage_row(c, &target_model, status.as_u16(), self.origin, started);

        if !status.is_success() {
            let body = resp.bytes().await.unwrap_or_default();
            let _ = store.record(&row);
            eprintln!(
                "llmx: {}/{} {} -> HTTP {}: {}",
                c.provider.name,
                c.account,
                target_model,
                status.as_u16(),
                crate::util::fmt::truncate(&String::from_utf8_lossy(&body).replace('\n', " "), 400)
            );
            let failure = Failure { status, headers: rh, body };
            return if limits::on_failure(store, c, status, &failure.headers) {
                Attempt::Next(Some(failure))
            } else {
                Attempt::Done(failure.into_response())
            };
        }

        if let (true, Some(k)) = (c.provider.subscription, &c.key) {
            let _ = store.kv_set(&keys::active(&c.provider.name), &k.id);
        }
        let rec = record::Recorder::new(store, row);
        Attempt::Done(match c.provider.kind {
            Kind::Anthropic => pipe::anthropic(resp, rec),
            Kind::Openai if self.json.and_then(|b| b.get("stream")).and_then(Value::as_bool).unwrap_or(false) => {
                pipe::openai_as_anthropic(resp, &target_model, rec)
            }
            Kind::Openai => {
                let v: Value = resp.json().await.unwrap_or(json!({}));
                let (msg, tokens) = translate::response_from_openai(&v, &target_model);
                rec.set(tokens);
                axum::Json(msg).into_response()
            }
        })
    }
}

/// Text of the last user message (for `llmx/auto`).
pub fn last_user_text(b: &Value) -> String {
    b.get("messages")
        .and_then(Value::as_array)
        .and_then(|m| m.iter().rev().find(|x| x.get("role").and_then(Value::as_str) == Some("user")))
        .map(|m| match m.get("content") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Array(a)) => a.iter().filter_map(|x| x.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n"),
            _ => String::new(),
        })
        .unwrap_or_default()
}
