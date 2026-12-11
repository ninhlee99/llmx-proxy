//! Points Claude Code at the proxy (env.ANTHROPIC_BASE_URL in settings.json).

use anyhow::Result;
use serde_json::{json, Value};

use crate::util::claude_settings;

pub enum Outcome {
    Set,
    Already,
    /// Someone else's base URL is configured; left alone.
    Foreign(String),
}

pub fn set(base: &str) -> Result<Outcome> {
    let mut out = Outcome::Already;
    claude_settings::edit(|o| {
        let Some(env) = o.entry("env").or_insert(json!({})).as_object_mut() else { return Ok(false) };
        match env.get("ANTHROPIC_BASE_URL").and_then(Value::as_str) {
            Some(b) if b == base => Ok(false),
            Some(other) => {
                out = Outcome::Foreign(other.to_string());
                Ok(false)
            }
            None => {
                env.insert("ANTHROPIC_BASE_URL".into(), json!(base));
                out = Outcome::Set;
                Ok(true)
            }
        }
    })?;
    Ok(out)
}

/// Removes it only when it is ours.
pub fn unset(base: &str) -> Result<bool> {
    claude_settings::edit(|o| {
        let Some(env) = o.get_mut("env").and_then(Value::as_object_mut) else { return Ok(false) };
        if env.get("ANTHROPIC_BASE_URL").and_then(Value::as_str) == Some(base) {
            env.remove("ANTHROPIC_BASE_URL");
            return Ok(true);
        }
        Ok(false)
    })
}
