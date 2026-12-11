//! Adds / removes the UserPromptSubmit hook in Claude Code's settings.json.

use anyhow::{Context, Result};
use serde_json::{json, Value};

use crate::util::claude_settings;

fn is_ours(entry: &Value) -> bool {
    let s = entry.to_string();
    s.contains("llmx") && s.contains("hook prompt")
}

pub fn install() -> Result<()> {
    let cmd = format!("{} hook prompt", std::env::current_exe()?.display());
    let changed = claude_settings::edit(|o| {
        let list = o
            .entry("hooks")
            .or_insert(json!({}))
            .as_object_mut()
            .context("hooks is not an object")?
            .entry("UserPromptSubmit")
            .or_insert(json!([]))
            .as_array_mut()
            .context("UserPromptSubmit is not a list")?;
        if list.iter().any(is_ours) {
            return Ok(false);
        }
        list.push(json!({"hooks": [{"type": "command", "command": cmd, "timeout": 5}]}));
        Ok(true)
    })?;
    println!("✓ prompt hook {} in {}", if changed { "added" } else { "already" }, claude_settings::path().display());
    Ok(())
}

pub fn uninstall() -> Result<()> {
    let changed = claude_settings::edit(|o| {
        let Some(list) = o.get_mut("hooks").and_then(|h| h.get_mut("UserPromptSubmit")).and_then(Value::as_array_mut) else {
            return Ok(false);
        };
        let before = list.len();
        list.retain(|e| !is_ours(e));
        Ok(list.len() != before)
    })?;
    println!("{}", if changed { "✓ prompt hook removed" } else { "no llmx prompt hook found" });
    Ok(())
}
