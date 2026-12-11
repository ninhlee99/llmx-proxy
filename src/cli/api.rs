//! `llmx api ...`: providers and their API keys (several keys per provider).

use anyhow::{bail, Result};

use super::args::ApiArgs;
use crate::config::{self, Config, Key, Kind, Provider};
use crate::secrets;
use crate::util::{fmt, tty};

pub fn run(a: ApiArgs) -> Result<()> {
    if a.list {
        return list();
    }
    if let Some(target) = a.rm {
        return remove(&target);
    }
    let mut cfg = Config::load()?;
    let name = a.provider.clone().or(a.preset.clone()).ok_or_else(|| anyhow::anyhow!("name a preset (`llmx api openrouter ...`) or pass --provider"))?;

    if cfg.provider(&name).is_none() {
        let (kind, base_url) = match (&a.endpoint, a.preset.as_deref().and_then(config::preset)) {
            (Some(url), _) => (parse_kind(a.kind.as_deref())?, url.clone()),
            (None, Some((k, url))) => (k, url.to_string()),
            (None, None) => bail!("unknown preset {name}; pass --endpoint <url> (and --kind anthropic if it speaks the Anthropic API)"),
        };
        cfg.providers.push(Provider {
            name: name.clone(),
            kind,
            base_url,
            subscription: false,
            external: a.external,
            threshold: 0.9,
            keys: vec![],
            limits: vec![],
            enabled: true,
        });
        println!("✓ provider {name} added");
    } else if let Some(url) = &a.endpoint {
        cfg.provider_mut(&name)?.base_url = url.clone();
        println!("✓ {name} endpoint set to {url}");
    }

    let p = cfg.provider_mut(&name)?;
    if p.subscription {
        bail!("{name} holds Claude accounts: use `llmx login claude --profile <name>`");
    }
    if a.external {
        p.external = true;
    }
    let key = match a.api_key {
        Some(k) if k != "-" => Some(k),
        Some(_) => Some(tty::read_secret(&format!("API key for {name} (hidden): "))?),
        None => None,
    };
    if let Some(key) = key.filter(|k| !k.is_empty()) {
        let id = next_id(p);
        let key_ref = if key.starts_with("env:") || !cfg!(target_os = "macos") {
            key
        } else {
            let acct = format!("{name}:{id}");
            secrets::set(&acct, &key)?;
            format!("keychain:{acct}")
        };
        let label = a.label.unwrap_or_else(|| format!("{name}-{id}"));
        p.keys.push(Key { id: id.clone(), label, key: key_ref });
        println!("✓ key {id} added to {name} ({} keys)", p.keys.len());
    }
    cfg.save()?;
    if cfg.routing.easy.is_empty() && cfg.routing.medium.is_empty() && cfg.routing.hard.is_empty() {
        println!("  Use it as a fallback: llmx route set medium {name}/<model>");
    }
    Ok(())
}

fn parse_kind(k: Option<&str>) -> Result<Kind> {
    Ok(match k.unwrap_or("openai") {
        "openai" => Kind::Openai,
        "anthropic" => Kind::Anthropic,
        other => bail!("--kind is openai or anthropic, not {other}"),
    })
}

fn next_id(p: &Provider) -> String {
    (1..).map(|n| format!("k{n}")).find(|id| !p.keys.iter().any(|k| &k.id == id)).unwrap()
}

fn list() -> Result<()> {
    let cfg = Config::load()?;
    for p in cfg.providers.iter().filter(|p| !p.subscription) {
        println!(
            "{}  {:?}  {}{}{}",
            p.name,
            p.kind,
            p.base_url,
            if p.external { "  external" } else { "" },
            if p.enabled { "" } else { "  DISABLED" }
        );
        for k in &p.keys {
            println!("    {:<6} {:<22} {}", k.id, k.display(), fmt::mask(&k.key));
        }
    }
    Ok(())
}

fn remove(target: &str) -> Result<()> {
    let mut cfg = Config::load()?;
    let (name, key_id) = match target.split_once('/') {
        Some((p, k)) => (p, Some(k)),
        None => (target, None),
    };
    let p = cfg.provider_mut(name)?;
    if p.subscription {
        bail!("{name} holds Claude accounts: use `llmx logout claude --profile <name>`");
    }
    let removed: Vec<Key> = match key_id {
        Some(id) => {
            let Some(i) = p.keys.iter().position(|k| k.id == id) else { bail!("no key {id} in {name}") };
            vec![p.keys.remove(i)]
        }
        None => p.keys.drain(..).collect(),
    };
    for k in &removed {
        if let Some(acct) = k.key.strip_prefix("keychain:") {
            secrets::delete(acct);
        }
    }
    if key_id.is_none() {
        cfg.providers.retain(|p| p.name != name);
    }
    cfg.save()?;
    println!("✓ removed {target}");
    Ok(())
}
