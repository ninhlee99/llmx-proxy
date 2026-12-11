//! `llmx run "<task>"`: pick an agent CLI by task difficulty and
//! availability. When one stops on a usage limit, its next login profile is
//! tried, then the next agent. Each CLI uses its own official login.

mod exec;

use anyhow::{bail, Result};

use crate::accounts::{profiles, tools};
use crate::classify::{self, Tier};
use crate::config::{Agent, Config};
use crate::store::{self, keys, Store};

pub use exec::on_path;

/// One way to run the task: an agent with one of its profiles (or none).
struct Attempt<'a> {
    agent: &'a Agent,
    profile: Option<String>,
}

impl Attempt<'_> {
    fn id(&self) -> String {
        match &self.profile {
            Some(p) => format!("{}:{p}", self.agent.name),
            None => self.agent.name.clone(),
        }
    }
}

/// Profiles of an agent's tool, the active one first. Claude has none here:
/// its accounts switch inside the proxy.
fn profiles_of(store: &Store, agent: &str) -> Vec<Option<String>> {
    if agent == "claude" || tools::get(agent).is_err() {
        return vec![None];
    }
    let mut all = profiles::names(agent);
    if let Some(a) = profiles::active(store, agent) {
        all.retain(|p| *p != a);
        all.insert(0, a);
    }
    if all.is_empty() {
        vec![None]
    } else {
        all.into_iter().map(Some).collect()
    }
}

fn plan<'a>(cfg: &'a Config, store: &Store, tier: Tier, only: Option<&str>) -> Vec<Attempt<'a>> {
    let mut agents: Vec<&Agent> = cfg
        .agents
        .iter()
        .filter(|a| a.enabled && only.is_none_or(|o| o == a.name))
        .filter(|a| a.argv.first().is_some_and(|b| on_path(b)))
        .collect();
    // Agents made for this tier first, the rest as a last resort.
    agents.sort_by_key(|a| !a.tiers.iter().any(|t| t == tier.as_str()));
    agents
        .into_iter()
        .flat_map(|a| profiles_of(store, &a.name).into_iter().map(move |profile| Attempt { agent: a, profile }))
        .filter(|at| store.cooldown(keys::AGENT_PROVIDER, &at.id()).ok().flatten().is_none())
        .collect()
}

pub fn run(task: &str, tier: Option<Tier>, only: Option<&str>) -> Result<i32> {
    let cfg = Config::load()?;
    let store = Store::open_default()?;
    let verdict = classify::classify(task);
    let tier = tier.unwrap_or(verdict.tier);
    let why = if verdict.reasons.is_empty() { "default".into() } else { verdict.reasons.join("; ") };
    eprintln!("llmx: task tier {} ({why})", tier.as_str());

    let attempts = plan(&cfg, &store, tier, only);
    if attempts.is_empty() {
        bail!("no agent available (installed, enabled and not limited); see `llmx status`");
    }
    for at in attempts {
        let mut env = vec![];
        if let Some(p) = &at.profile {
            if profiles::active(&store, &at.agent.name).as_deref() != Some(p) {
                profiles::use_profile(&at.agent.name, p)?;
            }
            env = profiles::env(&at.agent.name, p);
        }
        eprintln!("llmx: → {}", at.id());
        let argv: Vec<String> = at.agent.argv.iter().map(|x| x.replace("{prompt}", task)).collect();
        let out = exec::run(&argv, &env)?;
        let _ = store.record(&store::Usage {
            provider: keys::AGENT_PROVIDER.into(),
            account: at.id(),
            model: format!("{} ({})", at.agent.name, tier.as_str()),
            status: if out.code == 0 { 200 } else if out.limited { 429 } else { 500 },
            origin: "llmx-run".into(),
            ..Default::default()
        });
        if out.limited {
            let _ = store.set_cooldown(keys::AGENT_PROVIDER, &at.id(), store::now() + 3600, "usage limit in output");
            eprintln!("llmx: {} hit a usage limit, trying the next one", at.id());
            continue;
        }
        return Ok(out.code);
    }
    bail!("every agent and profile reported a usage limit")
}
