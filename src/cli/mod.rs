//! Command dispatch. Each group of commands lives in its own file:
//!   args.rs         the grammar
//!   api.rs          llmx api (providers + keys)
//!   endpoint.rs     llmx endpoint (external API)
//!   config_cmds.rs  llmx provider | limit | route | cooldown
//!   info.rs         llmx status | stats | dash
//!   launch.rs       llmx claude | launch

mod api;
mod args;
mod config_cmds;
mod endpoint;
mod info;
mod launch;

use anyhow::Result;
use clap::Parser;

use crate::classify::{self, Tier};
use crate::config::Config;
use crate::integrations::{claude_hook, prompt_hook, slash};
use crate::store::Store;
use crate::{accounts, agents, daemon, paths, proxy, setup, update};
use args::{Cli, Cmd, HookCmd, ServeCmd};

pub fn main() {
    if let Err(e) = run(Cli::parse()) {
        eprintln!("llmx: {e:#}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    match cli.cmd {
        Cmd::Setup { no_env, auto_update } => setup::setup(!no_env, auto_update),
        Cmd::Update { finish: true, .. } => update::finish(),
        Cmd::Update { check, .. } => update::run(check),
        Cmd::Unsetup => setup::unsetup(),
        Cmd::Init => init(),
        Cmd::Serve { action: Some(a), .. } => match a {
            ServeCmd::Stop => daemon::stop(),
            ServeCmd::Restart => daemon::stop().and_then(|_| daemon::start(false)),
            ServeCmd::Status => daemon::status(),
            ServeCmd::Install => daemon::install(),
            ServeCmd::Uninstall => daemon::uninstall(),
            ServeCmd::Logs { n } => daemon::logs(n),
        },
        Cmd::Serve { daemon: true, action: None } => daemon::start(false),
        Cmd::Serve { daemon: false, action: None } => {
            let (cfg, store) = (Config::load()?, Store::open_default()?);
            tokio::runtime::Runtime::new()?.block_on(proxy::serve(cfg, store))
        }
        Cmd::Login { tool, profile, profile_flag, api_key, no_setup, snapshot, current_as } => {
            let profile = profile.or(profile_flag).unwrap_or_default();
            accounts::login(&tool, &profile, api_key, no_setup, snapshot, current_as.as_deref())
        }
        Cmd::Logout { tool, profile, profile_flag } => accounts::remove(&tool, &profile.or(profile_flag).unwrap_or_default()),
        Cmd::Sw { first, second } => match second {
            Some(profile) => accounts::use_profile(&first, &profile),
            None if first == "next" => accounts::claude::next(),
            None => accounts::use_profile("claude", &first),
        },
        Cmd::Profiles => accounts::list_all(),
        Cmd::Api(a) => api::run(a),
        Cmd::Endpoint(e) => endpoint::run(e),
        Cmd::Provider(c) => config_cmds::provider(c),
        Cmd::Limit(c) => config_cmds::limit(c),
        Cmd::Route(c) => config_cmds::route(c),
        Cmd::Cooldown(c) => config_cmds::cooldown(c),
        Cmd::Status => info::status(),
        Cmd::Stats { window, json } => info::stats(&window, json),
        Cmd::Dash { window, plain } => info::dashboard(&window, plain),
        Cmd::Classify { text } => {
            println!("{}", serde_json::to_string_pretty(&classify::classify(&text.join(" ")))?);
            Ok(())
        }
        Cmd::Hook(h) => match h {
            HookCmd::Prompt => {
                prompt_hook::run();
                Ok(())
            }
            HookCmd::Install => claude_hook::install(),
            HookCmd::Uninstall => claude_hook::uninstall(),
        },
        Cmd::Integrations { dry_run } => slash::install(dry_run),
        Cmd::Run { tier, agent, task } => {
            let code = agents::run(&task.join(" "), tier.as_deref().and_then(Tier::parse), agent.as_deref())?;
            std::process::exit(code)
        }
        Cmd::Claude { args } => launch::claude(args),
        Cmd::Launch { tool, args } => launch::tool(&tool, args),
    }
}

fn init() -> Result<()> {
    if paths::config_file().exists() {
        println!("config already at {}", paths::config_file().display());
    } else {
        Config::starter().save()?;
        println!("✓ wrote {}", paths::config_file().display());
    }
    Ok(())
}
