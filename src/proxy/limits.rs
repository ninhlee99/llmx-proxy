//! Rate-limit headers, cooldowns and the failover decision.
//!
//! A key (or Claude account) that answers "limited" is cooled down until it
//! frees up, then skipped; the request moves on to the provider's next key,
//! then to the next provider in the chain. When it frees up comes from, in
//! order: the reset headers, Gemini's `retryDelay` (a daily quota: until the
//! quota day ends), else a backoff that grows while the key keeps failing.

use std::collections::HashMap;

use axum::http::{HeaderMap, StatusCode};

use super::routing::Candidate;
use crate::store::{self, keys, Store};

/// Unix seconds from "1735000000", "30" (seconds from now), RFC 3339, or a
/// duration such as "6m0s", "1.5s", "20ms" (OpenAI-style reset headers).
pub fn parse_reset(v: &str) -> Option<i64> {
    let v = v.trim();
    if let Ok(n) = v.parse::<i64>() {
        return Some(if n > 1_000_000_000 { n } else { store::now() + n });
    }
    if let Ok(d) = chrono::DateTime::parse_from_rfc3339(v) {
        return Some(d.timestamp());
    }
    parse_duration(v).map(|s| store::now() + s.ceil() as i64)
}

/// Seconds in "1h2m3.5s", "20ms", "37s".
fn parse_duration(v: &str) -> Option<f64> {
    let (mut total, mut num, mut any) = (0.0, String::new(), false);
    let mut chars = v.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch.is_ascii_digit() || ch == '.' {
            num.push(ch);
            continue;
        }
        let n: f64 = num.parse().ok()?;
        num.clear();
        total += match ch {
            'h' => n * 3600.0,
            'm' if chars.peek() == Some(&'s') => {
                chars.next();
                n / 1000.0
            }
            'm' => n * 60.0,
            's' => n,
            _ => return None,
        };
        any = true;
    }
    (any && num.is_empty()).then_some(total)
}

/// Utilization 0.0-1.0 from "0.93" or "93".
pub fn parse_utilization(v: &str) -> Option<f64> {
    let f = v.trim().parse::<f64>().ok()?;
    Some(if f > 1.0 { f / 100.0 } else { f })
}

/// Store every rate-limit header seen, and cool the key down before the hard
/// limit: a utilization past the provider's threshold (Claude), or nothing
/// left in a window (`x-ratelimit-remaining-*: 0`, `anthropic-ratelimit-*-remaining: 0`).
pub fn observe(store: &Store, c: &Candidate, h: &HeaderMap) {
    let mut values: HashMap<String, String> = HashMap::new();
    for (name, value) in h {
        let n = name.as_str();
        if !n.contains("ratelimit") && n != "retry-after" {
            continue;
        }
        let Ok(v) = value.to_str() else { continue };
        let _ = store.set_ratelimit(&c.provider.name, &c.account, n, v);
        values.insert(n.to_string(), v.to_string());
    }
    let reset_of = |n: &str| values.get(n).and_then(|v| parse_reset(v));
    for (n, v) in &values {
        // Claude's unified windows: switch at the threshold.
        if let Some(prefix) = n.strip_suffix("-utilization") {
            let Some(f) = parse_utilization(v) else { continue };
            if f < c.provider.threshold {
                continue;
            }
            let until = reset_of(&format!("{prefix}-reset")).or_else(|| reset_of("anthropic-ratelimit-unified-reset")).unwrap_or(store::now() + 3600);
            let window = prefix.rsplit('-').next().unwrap_or("window");
            cool(store, c, until, &format!("{window} at {:.0}% (threshold {:.0}%)", f * 100.0, c.provider.threshold * 100.0));
            continue;
        }
        // API keys: a window with nothing left.
        let reset = if let Some(what) = n.strip_prefix("x-ratelimit-remaining-") {
            format!("x-ratelimit-reset-{what}")
        } else if let Some(what) = n.strip_prefix("anthropic-ratelimit-").and_then(|r| r.strip_suffix("-remaining")) {
            format!("anthropic-ratelimit-{what}-reset")
        } else {
            continue;
        };
        if v.trim() == "0" {
            if let Some(until) = reset_of(&reset).filter(|t| *t > store::now()) {
                cool(store, c, until, &format!("{} used up", reset.rsplit('-').next().unwrap_or("window")));
            }
        }
    }
}

fn cool(store: &Store, c: &Candidate, until: i64, reason: &str) {
    let _ = store.set_cooldown(&c.provider.name, &c.account, until, reason);
    eprintln!("llmx: {}/{} cooled down until {}: {reason}", c.provider.name, c.account, crate::util::fmt::when(until));
}

/// When a limited key frees up, from the response headers.
pub fn reset_from_headers(h: &HeaderMap) -> Option<i64> {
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
}

/// Gemini puts the wait in the body: `"retryDelay": "37s"`; a daily quota
/// (`...PerDay...`) frees up when the quota day ends (midnight Pacific).
fn reset_from_body(body: &str) -> Option<i64> {
    if body.contains("PerDay") {
        return Some(next_pacific_midnight(store::now()));
    }
    let i = body.find("\"retryDelay\"")?;
    let rest = &body[i + "\"retryDelay\"".len()..];
    let start = rest.find('"')? + 1;
    let end = start + rest[start..].find('"')?;
    parse_duration(&rest[start..end]).map(|s| store::now() + s.ceil() as i64)
}

/// Next 08:00 UTC: midnight in Pacific standard time (an hour late in summer).
fn next_pacific_midnight(now: i64) -> i64 {
    let day = 86400;
    let t = now - now.rem_euclid(day) + 8 * 3600;
    if t > now { t } else { t + day }
}

/// Words an upstream uses for a key it does not accept (Gemini says it with a 400).
const BAD_KEY: &[&str] = &["API_KEY_INVALID", "API key not valid", "invalid_api_key", "Incorrect API key", "invalid x-api-key", "API key expired"];

/// Limit errors with no reset time: wait 1 min, then 5, then 30.
const BACKOFF: [i64; 3] = [60, 300, 1800];

/// What a failed answer means for its key. Some(until, reason, whole
/// provider) = cool down and try the next candidate; None = hand the answer
/// back unchanged (other 4xx: failing over would change behavior callers
/// rely on).
fn failover_policy(store: &Store, c: &Candidate, status: StatusCode, h: &HeaderMap, body: &str) -> Option<(i64, String, bool)> {
    let now = store::now();
    let code = status.as_u16();
    let api_key = c.key.is_some();
    match code {
        429 => {
            let until = reset_from_headers(h).or_else(|| reset_from_body(body)).unwrap_or_else(|| {
                let k = keys::strikes(&c.provider.name, &c.account);
                let n = store.kv_get(&k).ok().flatten().filter(|(_, ts)| now - ts < 3600).and_then(|(v, _)| v.parse::<usize>().ok()).unwrap_or(0);
                let _ = store.kv_set(&k, &(n + 1).to_string());
                now + BACKOFF[n.min(BACKOFF.len() - 1)]
            });
            Some((until, "HTTP 429".into(), false))
        }
        // A pool token or API key that stops working is skipped for a while
        // (sign in again / fix the key); the caller's own login gets its 401
        // so Claude Code refreshes it.
        400 | 401 | 403 if api_key && (code != 400 || BAD_KEY.iter().any(|m| body.contains(m))) => {
            Some((now + 6 * 3600, format!("HTTP {code}: key rejected"), false))
        }
        402 if api_key => Some((now + 3600, "HTTP 402: out of credits".into(), false)),
        // Overloaded or failing: the whole provider (other keys too), briefly.
        529 | 503 => Some((now + 20, format!("HTTP {code}"), true)),
        500 | 502 | 504 => Some((now + 10, format!("HTTP {code}"), true)),
        _ => None,
    }
}

/// Apply the failover policy to a failed answer. Returns true when the
/// caller should try the next candidate.
pub fn on_failure(store: &Store, c: &Candidate, status: StatusCode, h: &HeaderMap, body: &[u8]) -> bool {
    let body = String::from_utf8_lossy(body);
    let Some((until, reason, whole)) = failover_policy(store, c, status, h, &body) else { return false };
    if whole && !c.provider.subscription {
        cool_provider(store, c, until, &reason);
    } else {
        cool(store, c, until, &reason);
    }
    true
}

/// Upstream unreachable: the whole provider, briefly.
pub fn on_unreachable(store: &Store, c: &Candidate) {
    let until = store::now() + 15;
    if c.provider.subscription {
        cool(store, c, until, "unreachable");
    } else {
        cool_provider(store, c, until, "unreachable");
    }
}

/// A success: the key's limit errors in a row start over.
pub fn on_success(store: &Store, c: &Candidate) {
    let k = keys::strikes(&c.provider.name, &c.account);
    if store.kv_get(&k).ok().flatten().is_some() {
        let _ = store.kv_set(&k, "0");
    }
}

fn cool_provider(store: &Store, c: &Candidate, until: i64, reason: &str) {
    for k in &c.provider.keys {
        let _ = store.set_cooldown(&c.provider.name, &k.display(), until, reason);
    }
    eprintln!("llmx: {} cooled down (all keys) until {}: {reason}", c.provider.name, crate::util::fmt::when(until));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(parse_duration("6m0s"), Some(360.0));
        assert_eq!(parse_duration("1.5s"), Some(1.5));
        assert_eq!(parse_duration("20ms"), Some(0.02));
        assert_eq!(parse_duration("1h2m3s"), Some(3723.0));
        assert_eq!(parse_duration("soon"), None);
        assert_eq!(parse_duration("12"), None);
    }

    #[test]
    fn gemini_body() {
        let now = store::now();
        let b = r#"[{"error":{"code":429,"status":"RESOURCE_EXHAUSTED","details":[{"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":"37s"}]}}]"#;
        let t = reset_from_body(b).unwrap();
        assert!((now + 37..=now + 39).contains(&t));
        let day = r#"{"error":{"details":[{"violations":[{"quotaId":"GenerateRequestsPerDayPerProjectPerModel-FreeTier"}]},{"retryDelay":"20s"}]}}"#;
        let t = reset_from_body(day).unwrap();
        assert!(t > now + 60 && t <= now + 86400 && t % 86400 == 8 * 3600);
        assert_eq!(reset_from_body("{}"), None);
    }

    #[test]
    fn pacific_midnight() {
        assert_eq!(next_pacific_midnight(0), 8 * 3600);
        assert_eq!(next_pacific_midnight(8 * 3600), 86400 + 8 * 3600);
    }
}
