//! Rate-limit headers, cooldowns and the failover decision.

use std::collections::HashMap;

use axum::http::{HeaderMap, StatusCode};

use super::routing::Candidate;
use crate::store::{self, Store};

/// Unix seconds from "1735000000", "30" (seconds from now) or RFC 3339.
pub fn parse_reset(v: &str) -> Option<i64> {
    let v = v.trim();
    if let Ok(n) = v.parse::<i64>() {
        return Some(if n > 1_000_000_000 { n } else { store::now() + n });
    }
    chrono::DateTime::parse_from_rfc3339(v).ok().map(|d| d.timestamp())
}

/// Utilization 0.0-1.0 from "0.93" or "93".
pub fn parse_utilization(v: &str) -> Option<f64> {
    let f = v.trim().parse::<f64>().ok()?;
    Some(if f > 1.0 { f / 100.0 } else { f })
}

/// Store every rate-limit header seen, and cool the account down when a
/// utilization figure crosses the provider's threshold (switch before the
/// hard limit). Header names are read generically: whatever upstream sends.
pub fn observe(store: &Store, c: &Candidate, h: &HeaderMap) {
    let mut utils: Vec<(String, f64)> = vec![];
    let mut resets: HashMap<String, i64> = HashMap::new();
    for (name, value) in h {
        let n = name.as_str();
        if !n.contains("ratelimit") && n != "retry-after" {
            continue;
        }
        let Ok(v) = value.to_str() else { continue };
        let _ = store.set_ratelimit(&c.provider.name, &c.account, n, v);
        if let Some(prefix) = n.strip_suffix("-utilization") {
            if let Some(f) = parse_utilization(v) {
                utils.push((prefix.to_string(), f));
            }
        } else if let Some(prefix) = n.strip_suffix("-reset") {
            if let Some(t) = parse_reset(v) {
                resets.insert(prefix.to_string(), t);
            }
        }
    }
    for (prefix, f) in utils {
        if f < c.provider.threshold {
            continue;
        }
        let until = resets
            .get(&prefix)
            .or_else(|| resets.get("anthropic-ratelimit-unified"))
            .copied()
            .unwrap_or(store::now() + 3600);
        let window = prefix.rsplit('-').next().unwrap_or("window");
        let reason = format!("{window} at {:.0}% (threshold {:.0}%)", f * 100.0, c.provider.threshold * 100.0);
        let _ = store.set_cooldown(&c.provider.name, &c.account, until, &reason);
        eprintln!("llmx: {}/{} cooled down: {reason}", c.provider.name, c.account);
    }
}

/// When a limited account frees up, from the response headers.
pub fn cooldown_until(h: &HeaderMap, default_secs: i64) -> i64 {
    let get = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).and_then(parse_reset);
    [
        "anthropic-ratelimit-unified-reset",
        "retry-after",
        "anthropic-ratelimit-requests-reset",
        "anthropic-ratelimit-tokens-reset",
        "anthropic-ratelimit-input-tokens-reset",
        "anthropic-ratelimit-output-tokens-reset",
        "x-ratelimit-reset-requests",
        "x-ratelimit-reset-tokens",
    ]
    .iter()
    .find_map(|k| get(k))
    .filter(|t| *t > store::now())
    .unwrap_or(store::now() + default_secs)
}

/// Some(cooldown seconds) = mark the account and try the next candidate.
/// None = hand the answer back to the caller unchanged.
pub fn failover_policy(status: StatusCode, c: &Candidate) -> Option<i64> {
    match status.as_u16() {
        429 => Some(60),
        529 | 503 => Some(20), // overloaded: provider-wide, move on briefly
        500 | 502 | 504 => Some(10),
        // A pool token that stops working is skipped (run setup-token again);
        // the caller's own login gets its 401 so Claude Code refreshes it.
        401 | 403 if c.key.is_some() => Some(6 * 3600),
        _ => None,
    }
}

/// Apply the failover policy to a failed answer: cooldown + usage row.
/// Returns true when the caller should try the next candidate.
pub fn on_failure(store: &Store, c: &Candidate, status: StatusCode, h: &HeaderMap) -> bool {
    let Some(secs) = failover_policy(status, c) else { return false };
    let reason = format!("HTTP {}", status.as_u16());
    let _ = store.set_cooldown(&c.provider.name, &c.account, cooldown_until(h, secs), &reason);
    eprintln!("llmx: {}/{} -> {reason}, failing over", c.provider.name, c.account);
    true
}
