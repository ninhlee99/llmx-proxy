//! `llmx hook prompt`: Claude Code's UserPromptSubmit hook. Rates the task
//! and stores the tier for the proxy's fallback choice. Prints nothing and
//! always exits 0: it never blocks or changes a prompt.

use std::io::Read;

use serde_json::Value;

use crate::classify;
use crate::store::{keys, Store};

pub fn run() {
    let mut s = String::new();
    if std::io::stdin().read_to_string(&mut s).is_err() {
        return;
    }
    let Ok(v) = serde_json::from_str::<Value>(&s) else { return };
    let text = v.get("prompt").and_then(Value::as_str).unwrap_or("").trim();
    if text.is_empty() || text.starts_with('/') {
        return;
    }
    let tier = classify::classify(text).tier.as_str();
    if let Ok(store) = Store::open_default() {
        let _ = store.kv_set(keys::TIER_LAST, tier);
        if let Some(id) = v.get("session_id").and_then(Value::as_str) {
            let _ = store.kv_set(&keys::tier(id), tier);
        }
    }
}
