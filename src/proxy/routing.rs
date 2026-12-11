//! Which accounts / keys to try for a request, in order.

use crate::classify::Tier;
use crate::config::{self, Config, Key, Kind, Provider};
use crate::store::{self, keys, Store};

use super::origin::Origin;

#[derive(Debug, Clone)]
pub struct Candidate {
    pub provider: Provider,
    /// None = forward the caller's own credential.
    pub key: Option<Key>,
    /// Account / key label used for cooldowns and usage rows.
    pub account: String,
    /// Model to send instead of the requested one (fallback chains).
    pub model: Option<String>,
}

/// Is this account usable now? Cooldowns and local token/request limits.
pub fn available(store: &Store, p: &Provider, account: &str) -> bool {
    if store.cooldown(&p.name, account).ok().flatten().is_some() {
        return false;
    }
    for l in &p.limits {
        if l.key.as_deref().is_some_and(|k| k != account) {
            continue;
        }
        let Ok(secs) = config::parse_window(&l.window) else { continue };
        let Ok((tokens, reqs)) = store.totals(&p.name, account, store::now() - secs) else { continue };
        if l.max_tokens.is_some_and(|m| tokens as f64 >= m as f64 * p.threshold) {
            return false;
        }
        if l.max_requests.is_some_and(|m| reqs as f64 >= m as f64 * p.threshold) {
            return false;
        }
    }
    true
}

/// Subscription: the active account first (sticky), then config order.
/// API keys: least used in the last 5h first, spreading load.
fn ordered_keys(store: &Store, p: &Provider) -> Vec<Key> {
    let mut list = p.keys.clone();
    if p.subscription {
        if let Ok(Some((active, _))) = store.kv_get(&keys::active(&p.name)) {
            if let Some(i) = list.iter().position(|k| k.id == active) {
                let k = list.remove(i);
                list.insert(0, k);
            }
        }
    } else {
        let since = store::now() - 5 * 3600;
        list.sort_by_key(|k| store.totals(&p.name, &k.display(), since).map(|t| t.0).unwrap_or(0));
    }
    list
}

fn push_provider(out: &mut Vec<Candidate>, store: &Store, p: &Provider, model: Option<&str>, caller: &str) {
    if !p.enabled {
        return;
    }
    if p.subscription && p.keys.is_empty() {
        if available(store, p, caller) {
            out.push(Candidate { provider: p.clone(), key: None, account: caller.into(), model: model.map(str::to_string) });
        }
        return;
    }
    for k in ordered_keys(store, p) {
        let label = k.display();
        let dup = out.iter().any(|c| c.provider.name == p.name && c.account == label && c.model.as_deref() == model);
        if !dup && available(store, p, &label) {
            out.push(Candidate { provider: p.clone(), key: Some(k), account: label, model: model.map(str::to_string) });
        }
    }
}

/// Tier for fallback selection: the model picked in Claude Code, refined by
/// the prompt classifier (haiku = background work, always easy).
pub fn pick_tier(cfg: &Config, store: &Store, model: &str, session: Option<&str>) -> Tier {
    let from_model = Tier::from_model(model);
    if from_model == Tier::Easy || !cfg.routing.use_classifier {
        return from_model;
    }
    let by_session = session.and_then(|s| store.kv_get(&keys::tier(s)).ok().flatten());
    let hit = by_session.or_else(|| store.kv_get(keys::TIER_LAST).ok().flatten().filter(|(_, ts)| store::now() - ts < keys::TIER_LAST_TTL));
    hit.and_then(|(t, _)| Tier::parse(&t)).unwrap_or(from_model)
}

/// Candidates in the order to try them.
pub fn candidates(cfg: &Config, store: &Store, origin: &Origin, model: &str, tier: Tier, caller: &str) -> Vec<Candidate> {
    let mut out = vec![];
    let external = origin.is_external();
    let allowed = |p: &Provider| !external || (p.external && !p.subscription);

    if external {
        // Explicit "provider/model".
        let (pname, m) = config::split_target(model);
        if let (Some(p), Some(m)) = (cfg.provider(pname), m) {
            if allowed(p) {
                push_provider(&mut out, store, p, Some(m), caller);
                return out;
            }
        }
        // Same model on an Anthropic API-key provider first.
        if !model.starts_with("llmx/") {
            for p in cfg.providers.iter().filter(|p| p.kind == Kind::Anthropic && allowed(p)) {
                push_provider(&mut out, store, p, None, caller);
            }
        }
    } else {
        for p in cfg.providers.iter().filter(|p| p.subscription) {
            push_provider(&mut out, store, p, None, caller);
        }
    }
    for t in cfg.chain(tier.as_str()) {
        let (pname, m) = config::split_target(t);
        if let Some(p) = cfg.provider(pname).filter(|p| allowed(p)) {
            push_provider(&mut out, store, p, m, caller);
        }
    }
    if out.is_empty() && !external {
        // Nowhere to switch to: never block Claude Code ourselves. Send it to
        // the active account and let upstream answer (Claude Code shows its
        // own limit message if the account really is out).
        out.extend(last_resort(cfg, store, caller));
    }
    out
}

/// The active (or caller's own) subscription account, cooldowns ignored.
fn last_resort(cfg: &Config, store: &Store, caller: &str) -> Option<Candidate> {
    let p = cfg.providers.iter().find(|p| p.subscription && p.enabled)?;
    let (key, account) = match ordered_keys(store, p).into_iter().next() {
        Some(k) => {
            let label = k.display();
            (Some(k), label)
        }
        None => (None, caller.to_string()),
    };
    Some(Candidate { provider: p.clone(), key, account, model: None })
}

/// Tier asked for by an `llmx/<tier>` or `llmx/auto` model name.
pub fn tier_alias(model: &str, last_user_text: impl FnOnce() -> String) -> Option<Tier> {
    match model.strip_prefix("llmx/")? {
        "auto" => Some(crate::classify::classify(&last_user_text()).tier),
        t => Tier::parse(t),
    }
}
