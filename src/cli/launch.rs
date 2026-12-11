//! `llmx launch <tool> ...`: start an agent CLI with its active profile
//! (cursor needs it: its key is an environment variable).

use std::os::unix::process::CommandExt;
use std::process::Command;

use anyhow::Result;

use crate::accounts::{profiles, tools};
use crate::store::Store;

pub fn tool(name: &str, args: Vec<String>) -> Result<()> {
    if name == "claude" {
        anyhow::bail!("run `claude` directly: `llmx setup` already points it at the proxy");
    }
    let t = tools::get(name)?;
    let mut cmd = Command::new(t.bin);
    cmd.args(&args);
    if let Some(p) = profiles::active(&Store::open_default()?, name) {
        cmd.envs(profiles::env(name, &p));
    }
    Err(cmd.exec().into())
}
