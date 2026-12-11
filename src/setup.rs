//! `llmx setup` / `llmx unsetup`: every step for auto-switch, in order.

use anyhow::Result;

use crate::config::Config;
use crate::integrations::{claude_env, claude_hook, claude_plugin, slash};
use crate::{daemon, paths};

pub fn setup(set_env: bool, auto_update: bool) -> Result<()> {
    // launchd, the hook and ANTHROPIC_BASE_URL all point at this binary: a
    // build folder that gets cleaned would leave Claude Code with no proxy.
    let exe = std::env::current_exe()?;
    if exe.components().any(|c| c.as_os_str() == "target") {
        anyhow::bail!("run setup from an installed binary, not {}: `cargo install --path .` then `llmx setup`", exe.display());
    }
    paths::ensure_root()?;
    if !paths::config_file().exists() {
        Config::starter().save()?;
        println!("✓ config written: {}", paths::config_file().display());
    }
    let cfg = Config::load()?;

    // 1. Proxy in the background (launchd on macOS: at login, restarted on crash).
    if cfg!(target_os = "macos") {
        daemon::install()?;
    } else {
        daemon::start(false)?;
    }
    let up = (0..30).any(|_| {
        let ok = daemon::healthy(&cfg);
        if !ok {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        ok
    });

    // 2. Task-tier hook.
    claude_hook::install()?;

    // 3. Claude Code -> proxy. Only when the proxy answers, so nothing breaks.
    if set_env {
        if up {
            let base = daemon::base_url(&cfg);
            match claude_env::set(&base)? {
                claude_env::Outcome::Set | claude_env::Outcome::Already => {
                    println!("✓ Claude Code goes through llmx ({base}); new sessions pick it up")
                }
                claude_env::Outcome::Foreign(other) => {
                    println!("⚠ settings.json already sets ANTHROPIC_BASE_URL={other}; left as is. `llmx claude` goes through llmx.")
                }
            }
        } else {
            println!("⚠ proxy not answering: ANTHROPIC_BASE_URL not set, Claude Code keeps working directly. See `llmx serve logs`.");
        }
    }

    // 4. Commands inside the agents.
    claude_plugin::install()?;
    slash::install(false)?;

    // 5. Daily `llmx update`, when asked.
    if auto_update {
        crate::update::install_auto()?;
    }

    let pct = cfg.providers.iter().find(|p| p.subscription).map(|p| p.threshold * 100.0).unwrap_or(90.0);
    println!(
        "\nNext, one per Claude account:\n  llmx login claude --profile <name>      (or /llmx login claude --profile <name> in Claude Code)\n\
         Auto-switch is on: at {pct:.0}% of a limit, or on a limit error, llmx moves to the next account mid-session.\n\
         Switch by hand: /llmx sw <name> in Claude Code, or `llmx sw <name>` in a terminal."
    );
    Ok(())
}

pub fn unsetup() -> Result<()> {
    let cfg = Config::load()?;
    if claude_env::unset(&daemon::base_url(&cfg))? {
        println!("✓ ANTHROPIC_BASE_URL removed from Claude Code settings");
    }
    claude_hook::uninstall()?;
    claude_plugin::uninstall();
    crate::update::uninstall_auto();
    slash::uninstall();
    if cfg!(target_os = "macos") {
        daemon::uninstall()?;
    }
    daemon::stop()?;
    println!("Config, accounts and history kept in {}", paths::root().display());
    Ok(())
}
