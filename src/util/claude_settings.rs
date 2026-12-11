//! Read-modify-write of Claude Code's settings.json, with a backup.

use std::path::PathBuf;

use anyhow::{Context, Result};
use serde_json::{Map, Value};

use crate::paths;

pub fn path() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| paths::home().join(".claude"))
        .join("settings.json")
}

/// Runs `f` on the settings object; writes (after a `.llmx-bak` backup)
/// only when `f` returns true.
pub fn edit(f: impl FnOnce(&mut Map<String, Value>) -> Result<bool>) -> Result<bool> {
    let p = path();
    let text = std::fs::read_to_string(&p).unwrap_or_else(|_| "{}".into());
    let mut v: Value = serde_json::from_str(&text).with_context(|| format!("parse {}", p.display()))?;
    let obj = v.as_object_mut().context("settings.json is not a JSON object")?;
    if !f(obj)? {
        return Ok(false);
    }
    if p.exists() {
        std::fs::copy(&p, p.with_extension("json.llmx-bak"))?;
    }
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(&p, serde_json::to_string_pretty(&v)? + "\n")?;
    Ok(true)
}
