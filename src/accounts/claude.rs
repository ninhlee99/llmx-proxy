//! Claude subscription accounts (the auto-switch pool).
//!
//! Each account gives one long-lived token through the official
//! `claude setup-token`; llmx keeps it in the Keychain. The proxy uses the
//! active one and moves to the next when it is limited, mid-session.

use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::config::{Config, Key};
use crate::store::{keys, Store};
use crate::util::{fmt, tty};
use crate::{secrets, stats};

pub fn subscription_provider(cfg: &Config) -> Result<String> {
    cfg.providers
        .iter()
        .find(|p| p.subscription)
        .map(|p| p.name.clone())
        .context("no subscription provider in config (run `llmx setup`)")
}

/// Add an account, or sign an existing one in again (its token is replaced).
pub fn add(name: &str, token: Option<String>, from_stdin: bool, run_setup: bool) -> Result<()> {
    let mut cfg = Config::load()?;
    let provider = subscription_provider(&cfg)?;
    let existed = cfg.provider(&provider).unwrap().keys.iter().any(|k| k.id == name);
    if existed {
        eprintln!("→ account {name} exists: signing it in again (its token is replaced).");
    }
    let token = match (token, from_stdin) {
        (Some(t), _) => t,
        (None, true) => {
            let mut s = String::new();
            std::io::stdin().read_line(&mut s)?;
            s.trim().to_string()
        }
        (None, false) => {
            if run_setup {
                eprintln!("→ Opening `claude setup-token`. Sign in in the browser as the account you want to call \"{name}\".");
                eprintln!("  (Signed in as another one there? Sign out in the browser first, or use a private window.)\n");
                let st = Command::new("claude").arg("setup-token").status().context("run `claude setup-token`")?;
                if !st.success() {
                    bail!("`claude setup-token` did not finish");
                }
            }
            tty::read_secret("\nPaste the token it printed (sk-ant-oat…, hidden): ")?
        }
    };
    if !token.starts_with("sk-ant-") {
        bail!("that does not look like a Claude token (expected sk-ant-oat… from `claude setup-token`)");
    }
    let key_ref = if cfg!(target_os = "macos") {
        let acct = format!("{provider}:{name}");
        secrets::set(&acct, &token)?;
        format!("keychain:{acct}")
    } else {
        token
    };
    let p = cfg.provider_mut(&provider)?;
    if let Some(k) = p.keys.iter_mut().find(|k| k.id == name) {
        k.key = key_ref;
        cfg.save()?;
        println!("✓ account {name} signed in again");
        show_limits(&cfg, name);
        return Ok(());
    }
    p.keys.push(Key { id: name.into(), label: name.into(), key: key_ref });
    let first = p.keys.len() == 1;
    cfg.save()?;
    if first {
        Store::open_default()?.kv_set(&keys::active(&provider), name)?;
    }
    println!("✓ account {name} added to {provider}{}", if first { " and set active" } else { "" });
    show_limits(&cfg, name);
    Ok(())
}

/// Fetch the account's limits right away, so `llmx stats` shows them before any
/// prompt. A failure only warns: the account is saved either way.
fn show_limits(cfg: &Config, name: &str) {
    let run = || -> Result<()> {
        let store = Store::open_default()?;
        let provider = subscription_provider(cfg)?;
        store.clear_ratelimits(&provider, name)?;
        store.clear_cooldown(Some(&provider), Some(name))?;
        if let Some((_, e)) = crate::proxy::probe::probe_accounts(cfg, &store, &[name.to_string()])?.into_iter().next() {
            bail!(e);
        }
        let s = stats::build(cfg, &store, "5h")?;
        if let Some(g) = s.groups.iter().find(|g| g.subscription && g.account == name) {
            for m in &g.meters {
                println!("{}", stats::meter_line(m));
            }
        }
        Ok(())
    };
    if let Err(e) = run() {
        eprintln!("⚠ could not fetch the limits of {name} yet: {e:#}");
    }
}

pub fn list(json: bool) -> Result<()> {
    let cfg = Config::load()?;
    let store = Store::open_default()?;
    let s = stats::build(&cfg, &store, "5h")?;
    let subs: Vec<_> = s.groups.iter().filter(|g| g.subscription).collect();
    if json {
        println!("{}", serde_json::to_string_pretty(&subs)?);
        return Ok(());
    }
    if subs.is_empty() {
        println!("No Claude accounts yet. Add one: llmx login claude <name>");
    }
    for g in subs {
        println!("{}", stats::group_title(g));
        for m in &g.meters {
            println!("{}", stats::meter_line(m));
        }
    }
    Ok(())
}

pub fn use_account(name: &str) -> Result<()> {
    let cfg = Config::load()?;
    let provider = subscription_provider(&cfg)?;
    if !cfg.provider(&provider).unwrap().keys.iter().any(|k| k.id == name) {
        bail!("no account {name} (see `llmx profiles`)");
    }
    let store = Store::open_default()?;
    store.kv_set(&keys::active(&provider), name)?;
    if let Some(c) = store.cooldown(&provider, name)? {
        println!("⚠ {name} is limited until {} ({}); llmx will skip it until then.", fmt::when(c.until), c.reason);
    }
    println!("✓ active account: {name} (applies to the next request, no restart needed)");
    Ok(())
}

/// Move the active marker to the next usable account.
pub fn next() -> Result<()> {
    let cfg = Config::load()?;
    let provider = subscription_provider(&cfg)?;
    let store = Store::open_default()?;
    let p = cfg.provider(&provider).unwrap();
    let cur = store.kv_get(&keys::active(&provider))?.map(|x| x.0);
    let n = p.keys.len();
    if n == 0 {
        bail!("no accounts");
    }
    let start = cur.and_then(|c| p.keys.iter().position(|k| k.id == c)).map(|i| i + 1).unwrap_or(0);
    for i in 0..n {
        let k = &p.keys[(start + i) % n];
        if crate::proxy::available(&store, p, &k.display()) {
            return use_account(&k.id);
        }
    }
    bail!("every account is limited right now (see `llmx profiles`)")
}

pub fn remove(name: &str) -> Result<()> {
    let mut cfg = Config::load()?;
    let provider = subscription_provider(&cfg)?;
    let p = cfg.provider_mut(&provider)?;
    let Some(i) = p.keys.iter().position(|k| k.id == name) else { bail!("no account {name}") };
    let k = p.keys.remove(i);
    if let Some(acct) = k.key.strip_prefix("keychain:") {
        secrets::delete(acct);
    }
    cfg.save()?;
    println!("✓ removed {name}");
    Ok(())
}
