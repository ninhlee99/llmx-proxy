//! The local proxy. Claude Code talks to it through ANTHROPIC_BASE_URL.
//!
//! Rules that keep it transparent and account-safe:
//! * A Claude Code request is forwarded byte for byte (model, tools, advisor,
//!   betas, thinking): only the credential changes, and only when the
//!   subscription provider holds an account pool.
//! * One account is used at a time ("active"), sticky until it is limited.
//! * A limited account (429, or a utilization header past the threshold) is
//!   cooled down until its reset and never touched before that.
//! * Subscription accounts serve Claude Code (/v1/*) only, never the API for
//!   other apps (/api/v1/*).
//! * Other 4xx errors are returned as they came: failing over would change
//!   behavior Claude Code relies on.
//!
//! Layout:
//!   app.rs         shared state (config hot reload, store, HTTP client)
//!   origin.rs      who is calling: Claude Code (/v1) or another app (/api/v1)
//!   routing.rs     which accounts / keys to try, in order
//!   limits.rs      rate-limit headers, cooldowns, failover policy
//!   forward.rs     upstream URL and headers (credential swap)
//!   record.rs      usage rows written when a response ends
//!   pipe.rs        streaming the upstream body back to the client
//!   response.rs    error / failure responses
//!   offline.rs     holding requests until the network comes back
//!   messages.rs    POST /v1/messages, /api/v1/messages (Anthropic format)
//!   openai.rs      POST /api/v1/chat/completions (OpenAI format)
//!   external.rs    /api/v1: models, doc, unknown paths
//!   passthrough.rs every other path (count_tokens, models, ...)
//!   probe.rs       an account's limits from a 1-token call (`llmx stats`)

mod app;
mod external;
mod forward;
mod limits;
mod messages;
mod offline;
mod openai;
mod origin;
mod passthrough;
mod pipe;
pub mod probe;
mod record;
mod response;
mod routing;

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Result;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use axum::Router;
use serde_json::json;

use crate::config::Config;
use crate::store::Store;

pub use app::App;
pub use routing::available;

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/llmx/health", get(|| async { axum::Json(json!({"ok": true, "version": env!("CARGO_PKG_VERSION")})) }))
        .route("/llmx/stats", get(stats))
        .route("/v1/messages", any(messages::handle))
        .route("/api/v1/messages", any(messages::external))
        .route("/api/v1/chat/completions", any(openai::handle))
        .route("/api/v1/models", get(external::models))
        .route("/api/v1/doc", get(external::doc))
        .route("/api/v1", any(external::not_found))
        .route("/api/v1/{*rest}", any(external::not_found))
        .fallback(passthrough::handle)
        .with_state(app)
}

pub async fn serve(cfg: Config, store: Store) -> Result<()> {
    let addr: SocketAddr = cfg.server.listen.parse()?;
    if !cfg.is_loopback() {
        anyhow::bail!("refusing to listen on {addr}: llmx has no auth, so it listens on this machine only (127.0.0.1)");
    }
    let app = App::new(cfg, store)?;
    tokio::spawn(offline::watch_wake(app.clone()));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    eprintln!("llmx: listening on http://{addr}");
    axum::serve(listener, router(app)).with_graceful_shutdown(shutdown()).await?;
    Ok(())
}

async fn shutdown() {
    let ctrl_c = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("SIGTERM handler");
        tokio::select! { _ = ctrl_c => {}, _ = term.recv() => {} }
    }
    #[cfg(not(unix))]
    let _ = ctrl_c.await;
}

#[derive(serde::Deserialize)]
struct StatsQ {
    window: Option<String>,
}

async fn stats(State(app): State<Arc<App>>, Query(q): Query<StatsQ>) -> Response {
    let cfg = app.config();
    match crate::stats::build(&cfg, &app.store, q.window.as_deref().unwrap_or("5h")) {
        Ok(s) => axum::Json(s).into_response(),
        Err(e) => response::error(StatusCode::INTERNAL_SERVER_ERROR, "api_error", &format!("{e:#}")),
    }
}

#[cfg(test)]
mod tests;
