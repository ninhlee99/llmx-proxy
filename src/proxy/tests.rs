//! End-to-end proxy tests against a fake upstream (no network, no real keys).

use std::net::SocketAddr;
use std::sync::{Arc, Mutex, OnceLock};

use axum::body::Bytes;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use serde_json::{json, Value};

use super::{router, App};
use crate::config::{Config, Key, Kind, Provider};
use crate::store::{keys, Store};

/// Seen by the fake upstream: (path, authorization, anthropic-beta, body).
type Seen = Arc<Mutex<Vec<(String, String, String, String)>>>;

fn isolate() {
    static ONCE: OnceLock<tempfile::TempDir> = OnceLock::new();
    ONCE.get_or_init(|| {
        let d = tempfile::tempdir().unwrap();
        // SAFETY: runs once, before any test reads it.
        unsafe { std::env::set_var("LLMX_HOME", d.path()) };
        d
    });
}

const SSE_OK: &str = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"model\":\"claude-x\",\"usage\":{\"input_tokens\":11,\"output_tokens\":1}}}\n\nevent: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":7}}\n\nevent: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";

/// Fake Anthropic + OpenAI upstream. Behavior by credential:
///   sk-ant-oat-limited -> 429 with a reset header
///   sk-ant-oat-hot     -> 200, 5h utilization 95%
///   sk-ant-oat-bad400  -> 400
///   sk-ant-oat-*       -> 200 SSE; /api/oauth/usage -> 403 (scope)
///   Bearer or-key      -> OpenAI stream
async fn upstream(seen: Seen) -> SocketAddr {
    let app = axum::Router::new().fallback(any(move |uri: Uri, h: HeaderMap, body: Bytes| {
        let seen = seen.clone();
        async move {
            let g = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
            let auth = g("authorization");
            seen.lock().unwrap().push((uri.path().to_string(), auth.clone(), g("anthropic-beta"), String::from_utf8_lossy(&body).into()));
            let reset = (crate::store::now() + 600).to_string();
            if uri.path() == "/api/oauth/usage" {
                return (StatusCode::FORBIDDEN, "scope").into_response();
            }
            if auth.contains("limited") {
                return (StatusCode::TOO_MANY_REQUESTS, [("anthropic-ratelimit-unified-reset", reset.as_str())], r#"{"type":"error"}"#).into_response();
            }
            if auth.contains("bad400") {
                return (StatusCode::BAD_REQUEST, r#"{"type":"error","error":{"type":"invalid_request_error"}}"#).into_response();
            }
            if auth.contains("or-key") {
                let s = "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":2}}\n\ndata: [DONE]\n\n";
                return ([("content-type", "text/event-stream")], s).into_response();
            }
            let mut r: Response = ([("content-type", "text/event-stream")], SSE_OK).into_response();
            if auth.contains("hot") {
                r.headers_mut().insert("anthropic-ratelimit-unified-5h-utilization", "0.95".parse().unwrap());
                r.headers_mut().insert("anthropic-ratelimit-unified-5h-reset", reset.parse().unwrap());
            }
            r
        }
    }));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    addr
}

fn key(id: &str, secret: &str) -> Key {
    Key { id: id.into(), label: id.into(), key: secret.into() }
}

fn provider(name: &str, kind: Kind, base: &str, subscription: bool, keys: Vec<Key>) -> Provider {
    Provider { name: name.into(), kind, base_url: base.into(), subscription, external: false, threshold: 0.9, keys, limits: vec![], enabled: true }
}

struct Env {
    proxy: String,
    store: Store,
    seen: Seen,
    _dir: tempfile::TempDir,
}

async fn start(make: impl FnOnce(&str) -> Config) -> Env {
    isolate();
    let seen: Seen = Arc::default();
    let up = format!("http://{}", upstream(seen.clone()).await);
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("t.db")).unwrap();
    let app = App::new(make(&up), store.clone()).unwrap();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, router(app)).await.unwrap() });
    Env { proxy, store, seen, _dir: dir }
}

fn pool(up: &str, secrets: &[(&str, &str)]) -> Config {
    let mut c = Config::default();
    c.providers.push(provider("claude", Kind::Anthropic, up, true, secrets.iter().map(|(i, s)| key(i, s)).collect()));
    c
}

const BODY: &str = r#"{"model":"claude-opus-5-5","max_tokens":5,"stream":true,"tools":[{"type":"advisor_20260301","name":"advisor"}],"messages":[{"role":"user","content":"hi"}]}"#;

async fn claude_code_call(proxy: &str) -> reqwest::Response {
    reqwest::Client::new()
        .post(format!("{proxy}/v1/messages?beta=true"))
        .header("authorization", "Bearer sk-ant-oat-callers-own")
        .header("anthropic-beta", "oauth-2025-04-20,advisor-tool-2026-03-01")
        .header("content-type", "application/json")
        .body(BODY)
        .send()
        .await
        .unwrap()
}

#[tokio::test]
async fn limited_account_fails_over_mid_session_with_body_untouched() {
    let env = start(|up| pool(up, &[("a", "sk-ant-oat-limited"), ("b", "sk-ant-oat-good")])).await;
    env.store.kv_set(&keys::active("claude"), "a").unwrap();

    let r = claude_code_call(&env.proxy).await;
    assert_eq!(r.status(), 200);
    let text = r.text().await.unwrap();
    assert!(text.contains("message_stop"));

    let seen = env.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2, "a then b");
    assert_eq!(seen[0].1, "Bearer sk-ant-oat-limited");
    assert_eq!(seen[1].1, "Bearer sk-ant-oat-good");
    assert_eq!(seen[1].0, "/v1/messages");
    assert_eq!(seen[1].3, BODY, "request body forwarded byte for byte (advisor tool kept)");
    assert!(seen[1].2.contains("advisor-tool-2026-03-01") && seen[1].2.contains("oauth-2025-04-20"));

    let cd = env.store.cooldown("claude", "a").unwrap().expect("a cooled down");
    assert!(cd.until > crate::store::now() + 500, "until the upstream reset");
    assert_eq!(env.store.kv_get(&keys::active("claude")).unwrap().unwrap().0, "b");

    // Next request goes straight to b: a is not touched before its reset.
    let _ = claude_code_call(&env.proxy).await.text().await;
    assert_eq!(env.seen.lock().unwrap().len(), 3);
    assert_eq!(env.seen.lock().unwrap()[2].1, "Bearer sk-ant-oat-good");

    // Usage recorded from the stream.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let rows = env.store.model_rows(0).unwrap();
    let b = rows.iter().find(|r| r.account == "b").unwrap();
    assert_eq!((b.input, b.output), (22, 14));
}

#[tokio::test]
async fn utilization_past_threshold_switches_before_the_hard_limit() {
    let env = start(|up| pool(up, &[("hot", "sk-ant-oat-hot"), ("b", "sk-ant-oat-good")])).await;
    let r = claude_code_call(&env.proxy).await;
    assert_eq!(r.status(), 200, "this request is still served");
    let _ = r.text().await;
    let cd = env.store.cooldown("claude", "hot").unwrap().expect("cooled at 95% >= 90%");
    assert!(cd.reason.contains("95%"));
    let _ = claude_code_call(&env.proxy).await.text().await;
    assert_eq!(env.seen.lock().unwrap().last().unwrap().1, "Bearer sk-ant-oat-good");
}

#[tokio::test]
async fn client_errors_come_back_unchanged_without_switching() {
    let env = start(|up| pool(up, &[("x", "sk-ant-oat-bad400"), ("b", "sk-ant-oat-good")])).await;
    let r = claude_code_call(&env.proxy).await;
    assert_eq!(r.status(), 400);
    assert_eq!(env.seen.lock().unwrap().len(), 1);
    assert!(env.store.cooldown("claude", "x").unwrap().is_none());
}

#[tokio::test]
async fn no_pool_forwards_the_callers_own_login() {
    let env = start(|up| pool(up, &[])).await;
    let _ = claude_code_call(&env.proxy).await.text().await;
    assert_eq!(env.seen.lock().unwrap()[0].1, "Bearer sk-ant-oat-callers-own");
}

#[tokio::test]
async fn external_apps_never_reach_subscription_accounts() {
    let env = start(|up| {
        let mut c = pool(up, &[("b", "sk-ant-oat-good")]);
        c.api.enabled = true;
        c.api.tokens.push(crate::config::ApiToken { name: "app".into(), token: "llmx-test".into() });
        c
    })
    .await;
    let r = reqwest::Client::new()
        .post(format!("{}/v1/messages", env.proxy))
        .header("authorization", "Bearer llmx-test")
        .body(BODY)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 429);
    assert!(env.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn usage_shows_the_switched_account_even_without_scope() {
    let env = start(|up| pool(up, &[("hot", "sk-ant-oat-hot")])).await;
    env.store.kv_set(&keys::active("claude"), "hot").unwrap();
    // One message so llmx has seen this account's headers...
    let _ = claude_code_call(&env.proxy).await.text().await;
    // ...it is now cooling down (95%), but /usage must still describe it.
    env.store.clear_cooldown(None, None).unwrap();
    let r = reqwest::Client::new()
        .get(format!("{}/api/oauth/usage", env.proxy))
        .header("authorization", "Bearer sk-ant-oat-callers-own")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let v: Value = r.json().await.unwrap();
    assert_eq!(v["five_hour"]["utilization"], json!(95.0));
    assert!(v["five_hour"]["resets_at"].is_string());
    assert_eq!(env.seen.lock().unwrap().last().unwrap().1, "Bearer sk-ant-oat-hot", "asked as the active account");
}

#[tokio::test]
async fn all_accounts_limited_falls_back_to_an_openai_provider() {
    let env = start(|up| {
        let mut c = pool(up, &[("a", "sk-ant-oat-limited")]);
        c.providers.push(provider("openrouter", Kind::Openai, &format!("{up}/v1"), false, vec![key("k1", "or-key")]));
        c.routing.hard = vec!["openrouter/some/model".into()];
        c.routing.use_classifier = false;
        c
    })
    .await;
    let r = claude_code_call(&env.proxy).await;
    assert_eq!(r.status(), 200);
    let text = r.text().await.unwrap();
    assert!(text.contains("\"text_delta\"") && text.contains("message_stop"), "{text}");
    let seen = env.seen.lock().unwrap().clone();
    assert_eq!(seen[1].0, "/v1/chat/completions");
    let sent: Value = serde_json::from_str(&seen[1].3).unwrap();
    assert_eq!(sent["model"], "some/model");
}

#[tokio::test]
async fn threshold_never_blocks_when_there_is_nowhere_to_switch() {
    let env = start(|up| pool(up, &[])).await; // caller's own login, no fallback
    let _ = claude_code_call(&env.proxy).await.text().await;
    // Pretend that login crossed the threshold.
    let label = env.store.model_rows(0).unwrap()[0].account.clone();
    env.store.set_cooldown("claude", &label, crate::store::now() + 600, "5h at 95%").unwrap();
    let r = claude_code_call(&env.proxy).await;
    assert_eq!(r.status(), 200, "still served by the same account");
    assert_eq!(env.seen.lock().unwrap().len(), 2);
}
