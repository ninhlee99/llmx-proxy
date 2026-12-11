//! Upstream URL and headers. The only change made to a Claude Code request
//! is the credential (when a pool account or API key is used).

use anyhow::Result;
use axum::http::{HeaderMap, HeaderValue};

use super::app::App;
use super::routing::Candidate;
use crate::config::Kind;

const OAUTH_BETA: &str = "oauth-2025-04-20";

/// Hop-by-hop and encoding headers never forwarded in either direction.
const HOP: &[&str] = &[
    "host", "content-length", "connection", "transfer-encoding", "accept-encoding", "keep-alive", "upgrade", "te",
    "proxy-connection",
];

/// Copy a response's headers to the client.
pub fn copy_response_headers(from: &HeaderMap, to: &mut HeaderMap) {
    for (k, v) in from {
        let n = k.as_str();
        if !HOP.contains(&n) && n != "content-encoding" {
            to.append(k.clone(), v.clone());
        }
    }
}

fn keep_incoming(name: &str, c: &Candidate) -> bool {
    if HOP.contains(&name) || name.starts_with("x-llmx") {
        return false;
    }
    let is_auth = name == "authorization" || name == "x-api-key";
    match c.provider.kind {
        Kind::Openai => !is_auth && !name.starts_with("anthropic-") && !name.starts_with("x-stainless"),
        Kind::Anthropic => !(is_auth && c.key.is_some()),
    }
}

fn set_beta(h: &mut HeaderMap, f: impl FnOnce(Vec<String>) -> Vec<String>) -> Result<()> {
    let cur: Vec<String> = h
        .get("anthropic-beta")
        .and_then(|v| v.to_str().ok())
        .map(|b| b.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect())
        .unwrap_or_default();
    let next = f(cur);
    if next.is_empty() {
        h.remove("anthropic-beta");
    } else {
        h.insert("anthropic-beta", HeaderValue::from_str(&next.join(","))?);
    }
    Ok(())
}

/// Headers for the upstream call: the caller's, with the credential swapped.
pub fn headers(app: &App, c: &Candidate, incoming: &HeaderMap) -> Result<HeaderMap> {
    let mut h = HeaderMap::new();
    for (k, v) in incoming {
        if keep_incoming(k.as_str(), c) {
            h.append(k.clone(), v.clone());
        }
    }
    let Some(k) = &c.key else { return Ok(h) };
    let secret = app.secret(k)?;
    match c.provider.kind {
        Kind::Openai => {
            h.insert("authorization", HeaderValue::from_str(&format!("Bearer {secret}"))?);
            h.insert("content-type", HeaderValue::from_static("application/json"));
        }
        // Subscription token (claude setup-token): OAuth bearer + its beta flag.
        Kind::Anthropic if secret.starts_with("sk-ant-oat") => {
            h.insert("authorization", HeaderValue::from_str(&format!("Bearer {secret}"))?);
            set_beta(&mut h, |mut b| {
                if !b.iter().any(|x| x == OAUTH_BETA) {
                    b.push(OAUTH_BETA.into());
                }
                b
            })?;
        }
        // API key: x-api-key, and no OAuth beta.
        Kind::Anthropic => {
            h.insert("x-api-key", HeaderValue::from_str(&secret)?);
            set_beta(&mut h, |b| b.into_iter().filter(|x| !x.starts_with("oauth-")).collect())?;
            if !h.contains_key("anthropic-version") {
                h.insert("anthropic-version", HeaderValue::from_static("2023-06-01"));
            }
        }
    }
    Ok(h)
}

/// base + path, without doubling /v1 for OpenAI-style bases.
pub fn join_url(base: &str, path_and_query: &str) -> String {
    let base = base.trim_end_matches('/');
    if base.ends_with("/v1") && path_and_query.starts_with("/v1/") {
        format!("{base}{}", &path_and_query[3..])
    } else {
        format!("{base}{path_and_query}")
    }
}
