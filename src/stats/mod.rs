//! One stats shape for every dashboard: `llmx stats --json`, the TUI, the
//! Claude Code /llmx dash pane and the /llmx/stats endpoint.

use anyhow::Result;
use serde::Serialize;

use crate::config::{self, Config};
use crate::store::{self, keys, ModelRow, Store};

mod plain;
pub use plain::{group_title, meter_line, render_plain};

#[derive(Debug, Serialize, Default, Clone)]
pub struct Totals {
    pub requests: u64,
    pub errors: u64,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl Totals {
    fn add(&mut self, r: &ModelRow) {
        self.requests += r.requests;
        self.errors += r.errors;
        self.input += r.input;
        self.output += r.output;
        self.cache_read += r.cache_read;
        self.cache_write += r.cache_write;
    }
}

#[derive(Debug, Serialize, Clone)]
pub struct Meter {
    /// "5h", "7d", ... (from the upstream's headers, or a local limit).
    pub name: String,
    /// 0.0 - 1.0
    pub used: f64,
    pub reset: Option<i64>,
    pub source: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct Group {
    pub provider: String,
    pub kind: String,
    pub account: String,
    pub subscription: bool,
    pub active: bool,
    /// ok | near | cooldown
    pub status: String,
    pub cooldown_until: Option<i64>,
    pub reason: Option<String>,
    pub meters: Vec<Meter>,
    pub totals: Totals,
    pub rows: Vec<ModelRow>,
}

#[derive(Debug, Serialize)]
pub struct Stats {
    pub window: String,
    pub since: i64,
    pub generated_at: i64,
    pub totals: Totals,
    pub groups: Vec<Group>,
}

pub fn since_for(window: &str) -> i64 {
    if window == "all" {
        return 0;
    }
    store::now() - config::parse_window(window).unwrap_or(5 * 3600)
}

fn meters(cfg: &Config, store: &Store, provider: &str, account: &str) -> Vec<Meter> {
    let mut out = vec![];
    let rl = store.ratelimits(provider, account).unwrap_or_default();
    for (name, value, _) in &rl {
        let Some(prefix) = name.strip_suffix("-utilization") else { continue };
        let Ok(mut f) = value.parse::<f64>() else { continue };
        if f > 1.0 {
            f /= 100.0;
        }
        let reset_name = format!("{prefix}-reset");
        let reset = rl.iter().find(|(n, _, _)| *n == reset_name).and_then(|(_, v, _)| v.parse::<i64>().ok());
        let label = prefix.rsplit('-').next().unwrap_or(prefix).to_string();
        out.push(Meter { name: label, used: f, reset, source: "upstream".into() });
    }
    if let Some(p) = cfg.provider(provider) {
        for l in &p.limits {
            if l.key.as_deref().is_some_and(|k| k != account) {
                continue;
            }
            let Ok(secs) = config::parse_window(&l.window) else { continue };
            let (tokens, reqs) = store.totals(provider, account, store::now() - secs).unwrap_or((0, 0));
            if let Some(m) = l.max_tokens.filter(|m| *m > 0) {
                out.push(Meter { name: format!("{} tok", l.window), used: tokens as f64 / m as f64, reset: None, source: "local".into() });
            }
            if let Some(m) = l.max_requests.filter(|m| *m > 0) {
                out.push(Meter { name: format!("{} req", l.window), used: reqs as f64 / m as f64, reset: None, source: "local".into() });
            }
        }
    }
    out
}

pub fn build(cfg: &Config, store: &Store, window: &str) -> Result<Stats> {
    let since = since_for(window);
    let rows = store.model_rows(since)?;
    let mut groups: Vec<Group> = vec![];

    let ensure = |groups: &mut Vec<Group>, provider: &str, account: &str| -> usize {
        if let Some(i) = groups.iter().position(|g| g.provider == provider && g.account == account) {
            return i;
        }
        let p = cfg.provider(provider);
        let active_id = p.filter(|p| p.subscription).and_then(|p| store.kv_get(&keys::active(&p.name)).ok().flatten()).map(|x| x.0);
        let active = match (p, &active_id) {
            (Some(p), Some(id)) => p.keys.iter().any(|k| &k.id == id && k.display() == account),
            _ => false,
        };
        groups.push(Group {
            provider: provider.into(),
            kind: p.map(|p| format!("{:?}", p.kind).to_lowercase()).unwrap_or_else(|| "removed".into()),
            account: account.into(),
            subscription: p.is_some_and(|p| p.subscription),
            active,
            status: "ok".into(),
            cooldown_until: None,
            reason: None,
            meters: vec![],
            totals: Totals::default(),
            rows: vec![],
        });
        groups.len() - 1
    };

    // Every configured account shows, used or not.
    for p in &cfg.providers {
        for k in &p.keys {
            ensure(&mut groups, &p.name, &k.display());
        }
    }
    // Subscription providers show only accounts in the pool; usage from other
    // labels (e.g. `login-*` from a Claude Code login) is not listed.
    let in_pool = |provider: &str, account: &str| {
        cfg.provider(provider).is_none_or(|p| !p.subscription || p.keys.iter().any(|k| k.display() == account))
    };
    for r in rows.into_iter().filter(|r| in_pool(&r.provider, &r.account)) {
        let i = ensure(&mut groups, &r.provider, &r.account);
        groups[i].totals.add(&r);
        groups[i].rows.push(r);
    }
    for c in store.cooldowns()?.into_iter().filter(|c| in_pool(&c.provider, &c.account)) {
        ensure(&mut groups, &c.provider, &c.account);
    }
    let mut totals = Totals::default();
    for g in &mut groups {
        g.meters = meters(cfg, store, &g.provider, &g.account);
        if let Some(c) = store.cooldown(&g.provider, &g.account)? {
            g.status = "cooldown".into();
            g.cooldown_until = Some(c.until);
            g.reason = Some(c.reason);
        } else if g.meters.iter().any(|m| m.used >= 0.75) {
            g.status = "near".into();
        }
        for r in &g.rows {
            totals.add(r);
        }
    }
    groups.sort_by(|a, b| (a.provider.as_str(), !a.active, a.account.as_str()).cmp(&(b.provider.as_str(), !b.active, b.account.as_str())));
    Ok(Stats { window: window.into(), since, generated_at: store::now(), totals, groups })
}
