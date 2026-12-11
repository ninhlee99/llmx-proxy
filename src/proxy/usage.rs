//! `/usage` in Claude Code reads GET /api/oauth/usage. Through llmx it is
//! asked with the active pool account, so it shows the account switched to.
//! A setup-token may lack the scope for that endpoint: then the answer is
//! built from the rate-limit headers llmx last saw for that same account.

use axum::response::{IntoResponse, Response};
use serde_json::{json, Map, Value};

use super::limits::{parse_reset, parse_utilization};
use super::routing::Candidate;
use crate::store::Store;

pub const PATH: &str = "/api/oauth/usage";

/// "anthropic-ratelimit-unified-5h" -> "five_hour", "...-7d" -> "seven_day",
/// "...-7d_opus" -> "seven_day_opus".
fn bucket(prefix: &str) -> Option<String> {
    let w = prefix.strip_prefix("anthropic-ratelimit-unified-")?;
    let (base, rest) = w.split_once('_').map(|(a, b)| (a, Some(b))).unwrap_or((w, None));
    let name = match base {
        "5h" => "five_hour",
        "7d" => "seven_day",
        _ => return None,
    };
    Some(match rest {
        Some(model) => format!("{name}_{model}"),
        None => name.to_string(),
    })
}

/// The usage payload rebuilt from stored headers; None when none were seen.
pub fn from_headers(store: &Store, c: &Candidate) -> Option<Value> {
    let rl = store.ratelimits(&c.provider.name, &c.account).ok()?;
    let mut out = Map::new();
    for (name, value, _) in &rl {
        let Some(prefix) = name.strip_suffix("-utilization") else { continue };
        let (Some(key), Some(u)) = (bucket(prefix), parse_utilization(value)) else { continue };
        let reset = rl
            .iter()
            .find(|(n, _, _)| *n == format!("{prefix}-reset"))
            .and_then(|(_, v, _)| parse_reset(v))
            .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
            .map(|d| d.to_rfc3339());
        out.insert(key, json!({"utilization": (u * 100.0).round(), "resets_at": reset}));
    }
    if out.is_empty() {
        return None;
    }
    for k in ["five_hour", "seven_day", "seven_day_opus", "seven_day_sonnet"] {
        out.entry(k).or_insert(Value::Null);
    }
    Some(Value::Object(out))
}

pub fn synthesized(store: &Store, c: &Candidate) -> Option<Response> {
    from_headers(store, c).map(|v| axum::Json(v).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn buckets() {
        assert_eq!(bucket("anthropic-ratelimit-unified-5h").as_deref(), Some("five_hour"));
        assert_eq!(bucket("anthropic-ratelimit-unified-7d").as_deref(), Some("seven_day"));
        assert_eq!(bucket("anthropic-ratelimit-unified-7d_opus").as_deref(), Some("seven_day_opus"));
        assert_eq!(bucket("anthropic-ratelimit-requests"), None);
    }
}
