//! `llmx provider | limit | route | cooldown`: small config edits.

use anyhow::{bail, Result};

use super::args::{CooldownCmd, LimitCmd, ProviderCmd, RouteCmd};
use crate::classify::Tier;
use crate::config::{self, Config, Kind, Limit};
use crate::store::Store;
use crate::util::fmt;

pub fn provider(c: ProviderCmd) -> Result<()> {
    let mut cfg = Config::load()?;
    match c {
        ProviderCmd::List => {
            for p in &cfg.providers {
                println!(
                    "{:<14} {:<9} {:<48} keys:{} {}{}{}",
                    p.name,
                    format!("{:?}", p.kind).to_lowercase(),
                    p.base_url,
                    p.keys.len(),
                    if p.subscription { "subscription " } else { "" },
                    if p.external { "external " } else { "" },
                    if p.enabled { "" } else { "DISABLED" }
                );
            }
            return Ok(());
        }
        ProviderCmd::Enable { name } => cfg.provider_mut(&name)?.enabled = true,
        ProviderCmd::Disable { name } => cfg.provider_mut(&name)?.enabled = false,
        ProviderCmd::External { name, on } => {
            let p = cfg.provider_mut(&name)?;
            if p.subscription {
                bail!("{name} holds Claude accounts: they serve Claude Code only, to keep them safe");
            }
            p.external = matches!(on.as_str(), "on" | "true" | "yes" | "1");
        }
    }
    cfg.save()?;
    println!("✓ saved");
    Ok(())
}

pub fn limit(c: LimitCmd) -> Result<()> {
    let mut cfg = Config::load()?;
    match c {
        LimitCmd::Set { provider, window, tokens, requests, key } => {
            config::parse_window(&window)?;
            if tokens.is_none() && requests.is_none() {
                bail!("give --tokens and/or --requests");
            }
            let p = cfg.provider_mut(&provider)?;
            p.limits.retain(|x| !(x.window == window && x.key == key));
            p.limits.push(Limit { window, max_tokens: tokens, max_requests: requests, key });
            println!("✓ limit saved");
        }
        LimitCmd::Threshold { provider, value } => {
            if !(0.05..=1.0).contains(&value) {
                bail!("threshold is between 0.05 and 1.0 (0.9 = switch at 90%)");
            }
            cfg.provider_mut(&provider)?.threshold = value;
            println!("✓ {provider} switches at {:.0}%", value * 100.0);
        }
        LimitCmd::Clear { provider } => {
            cfg.provider_mut(&provider)?.limits.clear();
            println!("✓ limits cleared");
        }
    }
    cfg.save()
}

pub fn route(c: RouteCmd) -> Result<()> {
    let mut cfg = Config::load()?;
    match c {
        RouteCmd::Set { tier, targets } => {
            let t = Tier::parse(&tier).ok_or_else(|| anyhow::anyhow!("tier is easy, medium or hard"))?;
            for x in &targets {
                let (p, m) = config::split_target(x);
                let Some(prov) = cfg.provider(p) else { bail!("unknown provider {p} in {x}") };
                if m.is_none() && prov.kind == Kind::Openai {
                    bail!("{x}: give a model, like {p}/<model>");
                }
            }
            match t {
                Tier::Easy => cfg.routing.easy = targets,
                Tier::Medium => cfg.routing.medium = targets,
                Tier::Hard => cfg.routing.hard = targets,
            }
            cfg.save()?;
            println!("✓ {} chain saved", t.as_str());
        }
        RouteCmd::Show => {
            println!("classifier: {}", if cfg.routing.use_classifier { "on" } else { "off" });
            for t in ["easy", "medium", "hard"] {
                let chain = cfg.chain(t);
                println!("{t:<7} claude accounts → {}", if chain.is_empty() { "(no fallback)".into() } else { chain.join(" → ") });
            }
        }
    }
    Ok(())
}

pub fn cooldown(c: CooldownCmd) -> Result<()> {
    let store = Store::open_default()?;
    match c {
        CooldownCmd::List => {
            for c in store.cooldowns()? {
                println!("{}/{}  until {}  {}", c.provider, c.account, fmt::when(c.until), c.reason);
            }
        }
        CooldownCmd::Clear { provider, account } => {
            let n = store.clear_cooldown(provider.as_deref(), account.as_deref())?;
            println!("✓ cleared {n}");
        }
    }
    Ok(())
}
