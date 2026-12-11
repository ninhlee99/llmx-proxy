//! /api/v1/*: the API for other apps, on whenever the proxy runs. Loopback
//! only and no auth; served by API-key providers, never Claude accounts.
//!   POST /api/v1/messages          Anthropic format
//!   POST /api/v1/chat/completions  OpenAI format
//!   GET  /api/v1/models            model names to send
//!   GET  /api/v1/doc               this, as a page

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use serde_json::{json, Value};

use super::app::App;
use super::response;
use crate::config::{Config, Kind};

pub const BASE: &str = "/api/v1";

/// `llmx/<tier>` aliases, then every `provider/model` in the fallback chains.
fn model_ids(cfg: &Config) -> Vec<String> {
    let mut ids: Vec<String> = ["llmx/auto", "llmx/easy", "llmx/medium", "llmx/hard"].map(String::from).to_vec();
    for t in cfg.routing.easy.iter().chain(&cfg.routing.medium).chain(&cfg.routing.hard) {
        if !ids.contains(t) {
            ids.push(t.clone());
        }
    }
    ids
}

pub async fn models(State(app): State<Arc<App>>) -> Response {
    let data: Vec<Value> = model_ids(&app.config()).iter().map(|id| json!({"id": id, "object": "model", "owned_by": "llmx"})).collect();
    axum::Json(json!({"object": "list", "data": data})).into_response()
}

pub async fn not_found() -> Response {
    response::error(StatusCode::NOT_FOUND, "not_found_error", "llmx: unknown path; see /api/v1/doc")
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub async fn doc(State(app): State<Arc<App>>) -> Html<String> {
    let cfg = app.config();
    let base = format!("http://{}{BASE}", cfg.server.listen);
    let providers: Vec<String> = cfg
        .providers
        .iter()
        .filter(|p| !p.subscription)
        .map(|p| format!("<li><code>{}</code> ({}, {} key{})</li>", esc(&p.name), if p.kind == Kind::Openai { "OpenAI" } else { "Anthropic" }, p.keys.len(), if p.keys.len() == 1 { "" } else { "s" }))
        .collect();
    let providers = if providers.is_empty() { "<li>none yet: <code>llmx api &lt;preset&gt; --api-key -</code></li>".to_string() } else { providers.concat() };
    let models: String = model_ids(&cfg).iter().map(|m| format!("<li><code>{}</code></li>", esc(m))).collect();
    Html(format!(
        r#"<!DOCTYPE html><html><head><meta charset="utf-8"><title>llmx API</title>
<style>body{{font:15px/1.5 system-ui,sans-serif;max-width:760px;margin:2rem auto;padding:0 1rem}}code,pre{{background:#8881;border-radius:4px;padding:.1em .3em}}pre{{padding:.8em;overflow-x:auto}}</style></head><body>
<h1>llmx API</h1>
<p>Base URL <code>{base}</code>. On whenever <code>llmx serve</code> runs. Listens on this machine only, no auth.
Served by API-key providers; Claude accounts are never used here (they serve Claude Code only).</p>
<h2>Routes</h2>
<ul>
<li><code>POST {BASE}/messages</code>: Anthropic Messages format</li>
<li><code>POST {BASE}/chat/completions</code>: OpenAI format (OpenAI-compatible providers)</li>
<li><code>GET {BASE}/models</code>: model names</li>
</ul>
<h2>Models</h2>
<p><code>llmx/auto</code> rates the task; <code>llmx/easy|medium|hard</code> pick that fallback chain (<code>llmx route set</code>); or send <code>&lt;provider&gt;/&lt;model&gt;</code>.</p>
<ul>{models}</ul>
<h2>Providers</h2>
<ul>{providers}</ul>
<h2>Examples</h2>
<pre>curl {base}/chat/completions -H 'content-type: application/json' \
  -d '{{"model":"llmx/auto","messages":[{{"role":"user","content":"hi"}}]}}'</pre>
<pre>curl {base}/messages -H 'content-type: application/json' -H 'anthropic-version: 2023-06-01' \
  -d '{{"model":"llmx/auto","max_tokens":256,"messages":[{{"role":"user","content":"hi"}}]}}'</pre>
</body></html>"#
    ))
}
