//! `llmx stats`.

use anyhow::Result;

use crate::config::Config;
use crate::store::Store;
use crate::{stats, tui};

/// Fetches every Claude account's current limits first (one 1-token Haiku
/// call each), so the numbers are live, even right after a login.
pub fn stats(window: &str, plain: bool, json: bool, probe: bool) -> Result<()> {
    let (cfg, store) = (Config::load()?, Store::open_default()?);
    if probe {
        for (id, e) in crate::proxy::probe::probe_all(&cfg, &store)? {
            eprintln!("llmx: limits of {id} not fetched: {e}");
        }
    }
    if json {
        println!("{}", serde_json::to_string(&stats::build(&cfg, &store, window)?)?);
    } else if plain || !std::io::IsTerminal::is_terminal(&std::io::stdout()) {
        print!("{}", stats::render_plain(&stats::build(&cfg, &store, window)?));
    } else {
        tui::run(&store, window)?;
    }
    Ok(())
}
