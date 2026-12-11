//! `llmx endpoint ...`: the external API other apps call. Claude accounts
//! are never served there.

use anyhow::{bail, Result};

use super::args::{EndpointCmd, TokenCmd};
use crate::config::{ApiToken, Config};
use crate::daemon;
use crate::util::fmt;

fn new_token() -> String {
    format!("llmx-{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

pub fn run(c: EndpointCmd) -> Result<()> {
    let mut cfg = Config::load()?;
    match c {
        EndpointCmd::Enable => {
            if cfg.api.tokens.is_empty() {
                let t = new_token();
                cfg.api.tokens.push(ApiToken { name: "default".into(), token: t.clone() });
                println!("created token \"default\": {t}");
            }
            cfg.api.enabled = true;
            cfg.save()?;
            if !cfg.providers.iter().any(|p| p.external) {
                println!("⚠ no provider allows external use yet: llmx provider external <name> on");
            }
            daemon::ensure();
            info(&cfg);
        }
        EndpointCmd::Disable => {
            cfg.api.enabled = false;
            cfg.save()?;
            println!("✓ external endpoint disabled (Claude Code keeps working)");
        }
        EndpointCmd::Info => info(&cfg),
        EndpointCmd::Token(t) => match t {
            TokenCmd::Create { name } => {
                if cfg.api.tokens.iter().any(|t| t.name == name) {
                    bail!("token {name} exists");
                }
                let t = new_token();
                cfg.api.tokens.push(ApiToken { name, token: t.clone() });
                cfg.save()?;
                println!("{t}");
            }
            TokenCmd::List => {
                for t in &cfg.api.tokens {
                    println!("{:<16} {}", t.name, fmt::mask(&t.token));
                }
            }
            TokenCmd::Rm { name } => {
                cfg.api.tokens.retain(|t| t.name != name);
                cfg.save()?;
                println!("✓ removed");
            }
        },
    }
    Ok(())
}

fn info(cfg: &Config) {
    let base = daemon::base_url(cfg);
    let ext: Vec<&str> = cfg.providers.iter().filter(|p| p.external).map(|p| p.name.as_str()).collect();
    println!("external endpoint: {}", if cfg.api.enabled { "enabled" } else { "disabled" });
    println!("  Anthropic format : POST {base}/v1/messages");
    println!("  OpenAI format    : POST {base}/v1/chat/completions");
    println!("  models           : llmx/auto llmx/easy llmx/medium llmx/hard, or <provider>/<model>");
    println!("  auth             : Authorization: Bearer <token>   (llmx endpoint token list)");
    println!("  providers        : {}", if ext.is_empty() { "(none allowed yet)".into() } else { ext.join(", ") });
    println!("  Claude accounts are never served here (Claude Code only), to keep them safe.");
}
