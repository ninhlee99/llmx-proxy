//! End-to-end proxy tests against a fake upstream (no network, no real keys).

use std::net::SocketAddr;
use std::sync::{Arc, Mutex, OnceLock};

use axum::body::Bytes;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use serde_json::Value;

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
    upstream_on(seen, tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap())
}

fn upstream_on(seen: Seen, l: tokio::net::TcpListener) -> SocketAddr {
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
            if auth.contains("bare429") {
                return (StatusCode::TOO_MANY_REQUESTS, "slow down").into_response();
            }
            if auth.contains("gem-429") {
                return (StatusCode::TOO_MANY_REQUESTS, r#"[{"error":{"code":429,"status":"RESOURCE_EXHAUSTED","details":[{"retryDelay":"37s"}]}}]"#).into_response();
            }
            if auth.contains("gem-bad") {
                return (StatusCode::BAD_REQUEST, r#"[{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT"}}]"#).into_response();
            }
            if auth.contains("down") {
                return (StatusCode::SERVICE_UNAVAILABLE, "overloaded").into_response();
            }
            if auth.contains("or-key") {
                let s = "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":2}}\n\ndata: [DONE]\n\n";
                let left = if auth.contains("last") { "0" } else { "9" };
                return ([("content-type", "text/event-stream"), ("x-ratelimit-remaining-requests", left), ("x-ratelimit-reset-requests", "6m0s")], s).into_response();
            }
            let mut r: Response = ([("content-type", "text/event-stream")], SSE_OK).into_response();
            if auth.contains("hot") {
                r.headers_mut().insert("anthropic-ratelimit-unified-5h-utilization", "0.95".parse().unwrap());
                r.headers_mut().insert("anthropic-ratelimit-unified-5h-reset", reset.parse().unwrap());
            }
            r
        }
    }));
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    addr
}

fn key(id: &str, secret: &str) -> Key {
    Key { id: id.into(), label: id.into(), key: secret.into() }
}

fn provider(name: &str, kind: Kind, base: &str, subscription: bool, keys: Vec<Key>) -> Provider {
    Provider { name: name.into(), kind, base_url: base.into(), subscription, threshold: 0.9, keys }
}

struct Env {
    proxy: String,
    app: Arc<App>,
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
    let served = app.clone();
    tokio::spawn(async move { axum::serve(l, router(served)).await.unwrap() });
    Env { proxy, store, seen, app, _dir: dir }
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
async fn other_apps_never_reach_claude_accounts() {
    let env = start(|up| pool(up, &[("b", "sk-ant-oat-good")])).await;
    let c = reqwest::Client::new();
    for path in ["/api/v1/messages", "/api/v1/chat/completions"] {
        let r = c.post(format!("{}{path}", env.proxy)).header("content-type", "application/json").body(BODY).send().await.unwrap();
        assert_eq!(r.status(), 429, "{path}: nothing an app may use");
    }
    assert!(env.seen.lock().unwrap().is_empty(), "no Claude account was asked");
}

#[tokio::test]
async fn app_api_is_served_on_api_v1_with_an_api_key_provider() {
    let env = start(|up| {
        let mut c = pool(up, &[("b", "sk-ant-oat-good")]);
        c.providers.push(provider("openrouter", Kind::Openai, &format!("{up}/v1"), false, vec![key("k1", "or-key")]));
        c
    })
    .await;
    let body = r#"{"model":"openrouter/some/model","stream":true,"messages":[{"role":"user","content":"hi"}]}"#;
    let r = reqwest::Client::new().post(format!("{}/api/v1/chat/completions", env.proxy)).body(body).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let seen = env.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!((seen[0].0.as_str(), seen[0].1.as_str()), ("/v1/chat/completions", "Bearer or-key"));
}

#[tokio::test]
async fn api_doc_and_unknown_paths_stay_local() {
    let env = start(|up| pool(up, &[("b", "sk-ant-oat-good")])).await;
    let c = reqwest::Client::new();
    let doc = c.get(format!("{}/api/v1/doc", env.proxy)).send().await.unwrap();
    assert_eq!(doc.status(), 200);
    assert!(doc.text().await.unwrap().contains("/api/v1/chat/completions"));
    let models: Value = c.get(format!("{}/api/v1/models", env.proxy)).send().await.unwrap().json().await.unwrap();
    assert_eq!(models["data"][0]["id"], "llmx/auto");
    for path in ["/api/v1/x", "/api/v1/v1/messages"] {
        assert_eq!(c.get(format!("{}{path}", env.proxy)).send().await.unwrap().status(), 404, "{path}");
    }
    assert!(env.seen.lock().unwrap().is_empty(), "nothing forwarded upstream");
}

#[tokio::test]
async fn usage_keeps_claude_codes_own_login() {
    let env = start(|up| pool(up, &[("a", "sk-ant-oat-good")])).await;
    env.store.kv_set(&keys::active("claude"), "a").unwrap();
    let r = reqwest::Client::new()
        .get(format!("{}/api/oauth/usage", env.proxy))
        .header("authorization", "Bearer sk-ant-oat-callers-own")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403, "upstream answer handed back as is");
    assert_eq!(env.seen.lock().unwrap().last().unwrap().1, "Bearer sk-ant-oat-callers-own", "not the pool account");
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

#[tokio::test]
async fn probe_stores_limits_and_never_locks_on_a_bare_429() {
    let env = start(|up| pool(up, &[])).await;
    let seen: Seen = Arc::default();
    let base = format!("http://{}", upstream(seen.clone()).await);
    let cfg = pool(&base, &[("hot", "sk-ant-oat-hot"), ("lim", "sk-ant-oat-limited"), ("bad", "sk-ant-oat-bad400")]);
    let p = &cfg.providers[0];
    let client = reqwest::Client::new();
    let store = &env.store;

    super::probe::probe(&client, store, p, &p.keys[0]).await.unwrap();
    let rl = store.ratelimits("claude", "hot").unwrap();
    assert!(rl.iter().any(|(n, v, _)| n == "anthropic-ratelimit-unified-5h-utilization" && v == "0.95"));
    assert!(store.cooldown("claude", "hot").unwrap().is_some(), "95% is past the 90% threshold");

    assert!(super::probe::probe(&client, store, p, &p.keys[1]).await.is_err());
    assert!(store.cooldown("claude", "lim").unwrap().is_none(), "a 429 without limit headers never locks an account");

    assert!(super::probe::probe(&client, store, p, &p.keys[2]).await.is_err());

    let seen = seen.lock().unwrap().clone();
    assert!(seen.iter().all(|s| s.0 == "/v1/messages" && s.3.contains("\"max_tokens\":1") && s.2.contains("oauth-2025-04-20")));
    assert!(store.model_rows(0).unwrap().is_empty(), "a probe is not recorded as usage");
}

/// Several keys on one endpoint, several endpoints: each failing key is
/// cooled for as long as its answer says, and the request moves on.
#[tokio::test]
async fn api_keys_rotate_within_and_across_endpoints() {
    let env = start(|up| {
        let mut c = pool(up, &[]);
        let v1 = format!("{up}/v1");
        c.providers.push(provider("gemini", Kind::Openai, &v1, false, vec![key("k1", "gem-429"), key("k2", "gem-bad"), key("k3", "or-key-last")]));
        c.providers.push(provider("down", Kind::Openai, &v1, false, vec![key("d1", "down-1"), key("d2", "down-2")]));
        c.providers.push(provider("groq", Kind::Openai, &v1, false, vec![key("g1", "or-key")]));
        c.routing.medium = vec!["down/m".into(), "gemini/m".into(), "groq/m".into()];
        c.routing.use_classifier = false;
        c
    })
    .await;
    let call = || async {
        let body = r#"{"model":"llmx/medium","stream":true,"messages":[{"role":"user","content":"hi"}]}"#;
        reqwest::Client::new().post(format!("{}/api/v1/chat/completions", env.proxy)).body(body).send().await.unwrap()
    };
    let now = crate::store::now();
    let until = |p: &str, a: &str| env.store.cooldown(p, a).unwrap().map(|c| c.until - now);

    let r = call().await;
    assert_eq!(r.status(), 200);
    let tried: Vec<String> = env.seen.lock().unwrap().iter().map(|s| s.1.clone()).collect();
    assert_eq!(tried.first().map(String::as_str), Some("Bearer down-1"));
    assert!(!tried.iter().any(|t| t == "Bearer down-2"), "a 503 cools the whole provider: its other key is skipped");
    assert!(until("down", "d2").is_some_and(|s| s <= 20));
    let gem: Vec<&String> = tried.iter().filter(|t| t.contains("gem") || t.contains("last")).collect();
    assert_eq!(gem.len(), 3, "every gemini key tried in turn: {tried:?}");
    assert!(until("gemini", "k1").is_some_and(|s| (36..=39).contains(&s)), "retryDelay from the body");
    assert!(until("gemini", "k2").is_some_and(|s| s > 5 * 3600), "a key Gemini calls invalid (400) is skipped for hours");
    assert!(until("gemini", "k3").is_some_and(|s| (359..=361).contains(&s)), "remaining 0: cooled before it fails");
    assert!(until("groq", "g1").is_none());

    // Next call: the cooled keys are not asked again; the next endpoint answers.
    env.seen.lock().unwrap().clear();
    assert_eq!(call().await.status(), 200);
    let tried: Vec<String> = env.seen.lock().unwrap().iter().map(|s| s.1.clone()).collect();
    assert_eq!(tried, vec!["Bearer or-key"]);
}

#[tokio::test]
async fn a_429_with_no_reset_backs_off_longer_each_time() {
    let env = start(|up| {
        let mut c = pool(up, &[]);
        c.providers.push(provider("x", Kind::Openai, &format!("{up}/v1"), false, vec![key("k", "bare429")]));
        c
    })
    .await;
    let body = r#"{"model":"x/m","messages":[{"role":"user","content":"hi"}]}"#;
    let mut waits = vec![];
    for _ in 0..3 {
        env.store.clear_cooldown(None, None).unwrap();
        let r = reqwest::Client::new().post(format!("{}/api/v1/chat/completions", env.proxy)).body(body).send().await.unwrap();
        assert_eq!(r.status(), 429);
        waits.push(env.store.cooldown("x", "k").unwrap().unwrap().until - crate::store::now());
    }
    assert!(waits[0] <= 600 && waits[1] > waits[0] && waits[2] >= waits[1], "{waits:?}");
}

/// A pool whose upstream is down (nothing listening yet): the port to bring it up on later.
async fn offline_env() -> (Env, SocketAddr, Seen) {
    let free = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = free.local_addr().unwrap();
    drop(free);
    let env = start(|_| pool(&format!("http://{addr}"), &[("a", "sk-ant-oat-a"), ("b", "sk-ant-oat-b")])).await;
    (env, addr, Arc::default())
}

#[tokio::test]
async fn offline_requests_wait_for_the_network_instead_of_failing() {
    let (env, addr, seen) = offline_env().await;
    let back = seen.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(2500)).await;
        upstream_on(back, tokio::net::TcpListener::bind(addr).await.unwrap());
    });
    let r = claude_code_call(&env.proxy).await;
    assert_eq!(r.status(), 200);
    assert!(r.text().await.unwrap().contains("message_stop"));
    assert_eq!(seen.lock().unwrap().len(), 1, "sent once, when the network was back");
    // Offline is not the accounts' fault: none is cooled down.
    assert!(env.store.cooldowns().unwrap().is_empty());
}

#[tokio::test]
async fn a_held_request_the_client_gave_up_on_is_never_sent() {
    let (env, addr, seen) = offline_env().await;
    let c = reqwest::Client::builder().timeout(std::time::Duration::from_millis(1500)).build().unwrap();
    let r = c.post(format!("{}/v1/messages", env.proxy)).header("content-type", "application/json").body(BODY).send().await;
    assert!(r.is_err(), "client timed out while the proxy waited");
    upstream_on(seen.clone(), tokio::net::TcpListener::bind(addr).await.unwrap());
    // Past the proxy's next retries (1s, 2s, 4s).
    tokio::time::sleep(std::time::Duration::from_secs(8)).await;
    assert!(seen.lock().unwrap().is_empty(), "abandoned request was sent anyway");
}

#[tokio::test]
async fn an_unreachable_host_still_fails_over_when_another_answers() {
    let free = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead = format!("http://{}", free.local_addr().unwrap());
    drop(free);
    let env = start(|up| {
        let mut c = pool(&dead, &[("a", "sk-ant-oat-a")]);
        c.providers.push(provider("x", Kind::Openai, &format!("{up}/v1"), false, vec![key("k", "or-key")]));
        c.routing.hard = vec!["x/m".into()];
        c
    })
    .await;
    let r = claude_code_call(&env.proxy).await;
    assert_eq!(r.status(), 200);
    assert!(env.store.cooldown("claude", "a").unwrap().is_some(), "dead host cooled down as before");
}

/// Raw upstream whose first connection hangs, the way one opened before the
/// machine slept does: before the response (`midstream` false) or after the
/// first event. Later connections answer normally.
async fn hanging_upstream(midstream: bool) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        let mut first = true;
        loop {
            let (mut sock, _) = l.accept().await.unwrap();
            let hang = std::mem::take(&mut first);
            tokio::spawn(async move {
                let mut req = vec![];
                let mut buf = [0u8; 8192];
                while !String::from_utf8_lossy(&req).contains("\"messages\"") {
                    let n = sock.read(&mut buf).await.unwrap();
                    if n == 0 {
                        return;
                    }
                    req.extend_from_slice(&buf[..n]);
                }
                if hang {
                    if midstream {
                        let ev = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":1}}}\n\n";
                        let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n";
                        sock.write_all(format!("{head}{:x}\r\n{ev}\r\n", ev.len()).as_bytes()).await.unwrap();
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(600)).await;
                    return;
                }
                let head = format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", SSE_OK.len());
                sock.write_all(format!("{head}{SSE_OK}").as_bytes()).await.unwrap();
            });
        }
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn waking_from_sleep_cuts_a_hung_stream_so_the_client_retries() {
    use futures::StreamExt;
    let up = hanging_upstream(true).await;
    let env = start(|_| pool(&up, &[("a", "sk-ant-oat-a")])).await;
    let r = claude_code_call(&env.proxy).await;
    assert_eq!(r.status(), 200);
    let mut body = r.bytes_stream();
    assert!(body.next().await.unwrap().unwrap().starts_with(b"event: message_start"));
    env.app.network_reset();
    let end = tokio::time::timeout(std::time::Duration::from_secs(2), body.next()).await.expect("stream still hung after the reset");
    assert!(!matches!(end, Some(Ok(_))), "cut, not more data: {end:?}");
    // Claude Code's retry goes out on a fresh connection and succeeds.
    let r = claude_code_call(&env.proxy).await;
    assert_eq!(r.status(), 200);
    assert!(r.text().await.unwrap().contains("message_stop"));
}

#[tokio::test]
async fn waking_from_sleep_resends_a_request_still_waiting_for_its_answer() {
    let up = hanging_upstream(false).await;
    let env = start(|_| pool(&up, &[("a", "sk-ant-oat-a")])).await;
    let app = env.app.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        app.network_reset();
    });
    let r = tokio::time::timeout(std::time::Duration::from_secs(5), claude_code_call(&env.proxy)).await.expect("request hung after the reset");
    assert_eq!(r.status(), 200);
    assert!(r.text().await.unwrap().contains("message_stop"));
    assert!(env.store.cooldowns().unwrap().is_empty());
}
