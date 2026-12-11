//! Who is calling, by path: Claude Code on /v1/* (may use subscription
//! accounts), other apps on /api/v1/* (API-key providers only).

use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;

use super::response;
use crate::config::Config;

#[derive(Debug, Clone, PartialEq)]
pub enum Origin {
    ClaudeCode,
    External,
}

impl Origin {
    /// Value stored in usage rows.
    pub fn label(&self) -> String {
        match self {
            Origin::ClaudeCode => "claude-code".into(),
            Origin::External => "api".into(),
        }
    }
    pub fn is_external(&self) -> bool {
        matches!(self, Origin::External)
    }
}

/// The caller's credential, from x-api-key or Authorization: Bearer.
pub fn bearer(h: &HeaderMap) -> Option<String> {
    if let Some(v) = h.get("x-api-key").and_then(|v| v.to_str().ok()) {
        return Some(v.to_string());
    }
    h.get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")))
        .map(str::to_string)
}

/// A Claude Code call on /v1/*: it needs a credential of its own unless a
/// pool account can stand in.
pub fn claude_code(cfg: &Config, h: &HeaderMap) -> Result<Origin, Response> {
    let has_pool = cfg.providers.iter().any(|p| p.subscription && !p.keys.is_empty());
    if bearer(h).is_none() && !has_pool {
        return Err(response::error(StatusCode::UNAUTHORIZED, "authentication_error", "llmx: no credentials on request"));
    }
    Ok(Origin::ClaudeCode)
}

/// Name for the caller's own login in usage rows (no pool configured).
pub fn caller_label(h: &HeaderMap) -> String {
    if let Some(p) = h.get("x-llmx-profile").and_then(|v| v.to_str().ok()) {
        return p.to_string();
    }
    match bearer(h) {
        Some(t) => {
            use std::hash::{Hash, Hasher};
            let mut s = std::collections::hash_map::DefaultHasher::new();
            t.hash(&mut s);
            format!("login-{:06x}", s.finish() & 0xffffff)
        }
        None => "default".into(),
    }
}
