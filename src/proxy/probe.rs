//! An account's limits without waiting for a real prompt. A setup-token
//! lacks the `user:profile` scope /api/oauth/usage needs, and count_tokens
//! carries no rate-limit headers, so a 1-token message is sent: its answer
//! has the same `anthropic-ratelimit-unified-*` headers as any Claude Code
//! request. It costs that account one tiny Haiku call; no usage row is kept.

use std::time::Duration;

use anyhow::{bail, Result};

use super::limits;
use super::routing::Candidate;
use crate::config::{Config, Key, Provider};
use crate::store::Store;

const MODEL: &str = "claude-haiku-4-5";
const BODY: &str = r#"{"model":"claude-haiku-4-5","max_tokens":1,"messages":[{"role":"user","content":"quota"}]}"#;

/// Probe one account and store what its answer says about its limits.
pub async fn probe(client: &reqwest::Client, store: &Store, p: &Provider, k: &Key) -> Result<()> {
    let secret = k.resolve()?;
    if !secret.starts_with("sk-ant-oat") {
        bail!("not a Claude subscription token");
    }
    let url = format!("{}/v1/messages", p.base_url.trim_end_matches('/'));
    let resp = client
        .post(url)
        .bearer_auth(&secret)
        .header("anthropic-beta", "oauth-2025-04-20")
        .header("anthropic-version", "2023-06-01")
        .header("content-type", "application/json")
        .body(BODY)
        .send()
        .await?;
    let status = resp.status();
    let c = Candidate { provider: p.clone(), key: Some(k.clone()), account: k.display(), model: Some(MODEL.into()) };
    limits::observe(store, &c, resp.headers());
    match status.as_u16() {
        200..=299 => Ok(()),
        // A 429 with no limit headers is not this account's limit (e.g. a
        // model refused outside Claude Code): never lock the account for it.
        429 if resp.headers().get("anthropic-ratelimit-unified-status").is_some_and(|v| v == "rejected") => {
            limits::on_failure(store, &c, status, resp.headers(), b"");
            Ok(())
        }
        401 | 403 => bail!("token rejected (HTTP {}): sign in again with `llmx login claude {}`", status.as_u16(), k.id),
        s => bail!("upstream answered HTTP {s}"),
    }
}

/// Accounts in a cooldown are left alone: no request goes to a locked account.
fn probeable(store: &Store, provider: &str, account: &str) -> bool {
    store.cooldown(provider, account).ok().flatten().is_none()
}

/// Probe the given pool accounts concurrently (blocking). Returns the
/// failures as (account id, error).
pub fn probe_accounts(cfg: &Config, store: &Store, ids: &[String]) -> Result<Vec<(String, String)>> {
    let Some(p) = cfg.providers.iter().find(|p| p.subscription) else { return Ok(vec![]) };
    let ks: Vec<&Key> = p.keys.iter().filter(|k| ids.contains(&k.id)).collect();
    if ks.is_empty() {
        return Ok(vec![]);
    }
    let client = reqwest::Client::builder().timeout(Duration::from_secs(8)).build()?;
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let results = rt.block_on(futures::future::join_all(ks.iter().map(|k| probe(&client, store, p, k))));
    Ok(ks.iter().zip(results).filter_map(|(k, r)| r.err().map(|e| (k.id.clone(), format!("{e:#}")))).collect())
}

/// Fetch the current limits of every pool account not in a cooldown.
pub fn probe_all(cfg: &Config, store: &Store) -> Result<Vec<(String, String)>> {
    let Some(p) = cfg.providers.iter().find(|p| p.subscription) else { return Ok(vec![]) };
    let ids: Vec<String> = p.keys.iter().filter(|k| probeable(store, &p.name, &k.display())).map(|k| k.id.clone()).collect();
    probe_accounts(cfg, store, &ids)
}
