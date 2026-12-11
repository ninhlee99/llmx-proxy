//! `llmx threshold | route | cooldown`: small config edits.

use anyhow::{bail, Result};

use super::args::{CooldownCmd, RouteCmd};
use crate::classify::Tier;
use crate::config::{self, Config, Kind};
use crate::store::Store;
use crate::util::fmt;

/// `llmx threshold [provider] <percent>`: switch away at this share of a limit.
/// No arguments: show each provider's.
pub fn threshold(args: &[String]) -> Result<()> {
    let mut cfg = Config::load()?;
    let (provider, value) = match args {
        [] => {
            for p in &cfg.providers {
                println!("{:<14} {:.0}%", p.name, p.threshold * 100.0);
            }
            return Ok(());
        }
        [v] => (crate::accounts::claude::subscription_provider(&cfg)?, v),
        [p, v] => (p.clone(), v),
        _ => bail!("usage: llmx threshold [provider] <percent>, e.g. llmx threshold 90"),
    };
    let pct: f64 = value.trim_end_matches('%').parse().map_err(|_| anyhow::anyhow!("{value} is not a percent, e.g. 90"))?;
    if !(5.0..=100.0).contains(&pct) {
        bail!("give a percent from 5 to 100 (90 = switch at 90%)");
    }
    cfg.provider_mut(&provider)?.threshold = pct / 100.0;
    cfg.save()?;
    println!("✓ {provider} switches at {pct:.0}%");
    Ok(())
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
