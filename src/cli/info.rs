//! `llmx status | stats | dashboard`.

use anyhow::Result;

use crate::config::Config;
use crate::store::Store;
use crate::util::fmt;
use crate::{accounts, daemon, stats, tui};

pub fn status() -> Result<()> {
    daemon::status()?;
    println!();
    accounts::list_all()?;
    let cds = Store::open_default()?.cooldowns()?;
    if !cds.is_empty() {
        println!("\ncooldowns:");
        for c in cds {
            println!("  {}/{} until {} ({})", c.provider, c.account, fmt::when(c.until), c.reason);
        }
    }
    Ok(())
}

pub fn stats(window: &str, json: bool) -> Result<()> {
    let s = stats::build(&Config::load()?, &Store::open_default()?, window)?;
    if json {
        println!("{}", serde_json::to_string(&s)?);
    } else {
        print!("{}", stats::render_plain(&s));
    }
    Ok(())
}

pub fn dashboard(window: &str, plain: bool) -> Result<()> {
    let store = Store::open_default()?;
    if plain || !std::io::IsTerminal::is_terminal(&std::io::stdout()) {
        print!("{}", stats::render_plain(&stats::build(&Config::load()?, &store, window)?));
        Ok(())
    } else {
        tui::run(&store, window)
    }
}
