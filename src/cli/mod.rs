//! Command dispatch. Each group of commands lives in its own file:
//!   args.rs         the grammar
//!   api.rs          llmx api (providers + keys)
//!   config_cmds.rs  llmx threshold | route | cooldown
//!   info.rs         llmx stats
//!   launch.rs       llmx launch

mod api;
mod args;
mod config_cmds;
mod info;
mod launch;

use anyhow::Result;
use clap::Parser;

use crate::config::Config;
use crate::integrations::{claude_hook, prompt_hook, slash};
use crate::store::Store;
use crate::{accounts, daemon, proxy, setup, update};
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
        Cmd::Threshold { args } => config_cmds::threshold(&args),
        Cmd::Route(c) => config_cmds::route(c),
        Cmd::Cooldown(c) => config_cmds::cooldown(c),
        Cmd::Stats { window, plain, json, no_probe } => info::stats(&window, plain, json, !no_probe),
        Cmd::Hook(h) => match h {
            HookCmd::Prompt => {
                prompt_hook::run();
                Ok(())
            }
            HookCmd::Install => claude_hook::install(),
            HookCmd::Uninstall => claude_hook::uninstall(),
        },
        Cmd::Integrations { dry_run } => slash::install(dry_run),
        Cmd::Launch { tool, args } => launch::tool(&tool, args),
    }
}
