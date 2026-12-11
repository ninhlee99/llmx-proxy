//! `llmx claude ...` / `llmx launch <tool> ...`: start an agent CLI with the
//! right environment. Never blocks the user: without the proxy, Claude Code
//! starts directly.

use std::os::unix::process::CommandExt;
use std::process::Command;

use anyhow::Result;

use crate::accounts::{profiles, tools};
use crate::config::Config;
use crate::daemon;
use crate::store::Store;

pub fn claude(args: Vec<String>) -> Result<()> {
    let cfg = Config::load()?;
    let mut cmd = Command::new("claude");
    cmd.args(&args);
    if daemon::ensure() {
        cmd.env("ANTHROPIC_BASE_URL", daemon::base_url(&cfg));
    } else {
        eprintln!("llmx: proxy unavailable, starting Claude Code directly (no auto-switch this time)");
    }
    Err(cmd.exec().into())
}

pub fn tool(name: &str, args: Vec<String>) -> Result<()> {
    if name == "claude" {
        return claude(args);
    }
    let t = tools::get(name)?;
    let mut cmd = Command::new(t.bin);
    cmd.args(&args);
    if let Some(p) = profiles::active(&Store::open_default()?, name) {
        cmd.envs(profiles::env(name, &p));
    }
    Err(cmd.exec().into())
}
