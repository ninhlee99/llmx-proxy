//! POST /v1/messages (Claude Code) and /api/v1/messages (other apps,
//! Anthropic format, API-key providers only).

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
use super::origin::{self, Origin};
use super::{forward, limits, offline, pipe, record};
use crate::config::Kind;
use crate::store::keys;
use crate::translate;

pub async fn handle(State(app): State<Arc<App>>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let origin = match origin::claude_code(&app.config(), &headers) {
        Ok(o) => o,
        Err(r) => return r,
    };
    serve(app, origin, method, uri, headers, body).await
}

/// /api/v1/messages: same handling, forwarded upstream as /v1/messages.
pub async fn external(State(app): State<Arc<App>>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let query = uri.query().map(|q| format!("?{q}")).unwrap_or_default();
    let uri: Uri = format!("/v1/messages{query}").parse().unwrap_or_else(|_| Uri::from_static("/v1/messages"));
    serve(app, Origin::External, method, uri, headers, body).await
}

async fn serve(app: Arc<App>, origin: Origin, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    if method != Method::POST {
        return response::error(StatusCode::METHOD_NOT_ALLOWED, "invalid_request_error", "POST only");
    }
    let cfg = app.config();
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

    let mut hold = offline::Hold::new(cfg.server.offline_wait_secs, format!("{} {}", origin.label(), uri.path()));
    loop {
        let mut last: Option<Failure> = None;
        let mut answered = false;
        // Network errors in this pass: (candidate, error). A host that failed
        // is not tried again with another account in the same pass.
        let mut down: Vec<(&Candidate, Failure)> = vec![];
        for c in &cands {
            // A failure above may have cooled this API key too (its whole
            // provider). Claude accounts keep their place: the last resort is one.
            if !c.provider.subscription && !routing::available(&app.store, &c.provider, &c.account) {
                continue;
            }
            if down.iter().any(|(d, _)| d.provider.base_url == c.provider.base_url) {
                continue;
            }
            match ctx.try_candidate(c).await {
                Attempt::Done(r) => {
                    // An upstream answered, so the hosts that did not are down.
                    for (c, _) in down {
                        limits::on_unreachable(&app.store, c);
                    }
                    hold.resumed();
                    return r;
                }
                Attempt::Next(f) => {
                    answered |= f.is_some();
                    last = f.or(last);
                }
                Attempt::Unreachable(f) => down.push((c, f)),
            }
        }
        if answered || down.is_empty() {
            // Some upstream answered: the network is up, so the hosts that
            // did not are down. Cool them down and fail over as before.
            for (c, f) in down {
                limits::on_unreachable(&app.store, c);
                last = last.or(Some(f));
            }
            return last.map(Failure::into_response).unwrap_or_else(|| response::all_limited(&app.store, &cfg));
        }
        let err = down.swap_remove(0).1;
        // No upstream answered: this machine is offline. Wait, then try again.
        if !hold.wait(&err.message()).await {
            return err.into_response();
        }
    }
}

enum Attempt {
    Done(Response),
    Next(Option<Failure>),
    /// No HTTP answer: DNS, connect, reset, timeout.
    Unreachable(Failure),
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
        let reset = self.app.reset_signal();
        let resp = match offline::send(self.app.client().post(&url).headers(hdrs).body(payload), reset.clone()).await {
            Ok(r) => r,
            Err(offline::SendError::Network(e)) => return Attempt::Unreachable(Failure::unreachable(&e)),
            Err(offline::SendError::Other(e)) => {
                eprintln!("llmx: {}/{} unreachable: {e}", c.provider.name, c.account);
                limits::on_unreachable(store, c);
                return Attempt::Next(Some(Failure::unreachable(&e)));
            }
        };
        let status = resp.status();
        let rh = resp.headers().clone();
        limits::observe(store, c, &rh);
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
            return if limits::on_failure(store, c, status, &failure.headers, &failure.body) {
                Attempt::Next(Some(failure))
            } else {
                Attempt::Done(failure.into_response())
            };
        }

        limits::on_success(store, c);
        if let (true, Some(k)) = (c.provider.subscription, &c.key) {
            let _ = store.kv_set(&keys::active(&c.provider.name), &k.id);
        }
        let rec = record::Recorder::new(store, row);
        Attempt::Done(match c.provider.kind {
            Kind::Anthropic => pipe::anthropic(resp, reset, rec),
            Kind::Openai if self.json.and_then(|b| b.get("stream")).and_then(Value::as_bool).unwrap_or(false) => {
                pipe::openai_as_anthropic(resp, &target_model, reset, rec)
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
