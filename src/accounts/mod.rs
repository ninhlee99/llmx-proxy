//! Accounts and login profiles.
//!
//!   claude.rs    Claude subscription pool (proxy auto-switch)
//!   profiles.rs  login profiles of other agent CLIs
//!   tools.rs     what each CLI needs (login command, where it keeps auth)

pub mod claude;
pub mod profiles;
pub mod tools;

use anyhow::Result;

/// `llmx login <tool> --profile <name>`: one entry for every tool.
pub fn login(tool: &str, profile: &str, api_key: Option<String>, no_setup: bool) -> Result<()> {
    match tools::get(tool)?.auth {
        tools::Auth::ClaudeToken => claude::add(profile, api_key.filter(|k| k != "-"), false, !no_setup),
        _ => profiles::login(tool, profile, api_key),
    }
}

/// `llmx sw <tool> <profile>`.
pub fn use_profile(tool: &str, profile: &str) -> Result<()> {
    match tools::get(tool)?.auth {
        tools::Auth::ClaudeToken => claude::use_account(profile),
        _ => profiles::use_profile(tool, profile),
    }
}

/// `llmx logout <tool> --profile <name>`.
pub fn remove(tool: &str, profile: &str) -> Result<()> {
    match tools::get(tool)?.auth {
        tools::Auth::ClaudeToken => claude::remove(profile),
        _ => profiles::remove(tool, profile),
    }
}

/// `llmx profiles`: Claude pool + every other tool.
pub fn list_all() -> Result<()> {
    claude::list(false)?;
    println!();
    profiles::list()
}
