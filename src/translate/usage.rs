//! Token counts as both APIs report them.

use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

/// Usage block of an OpenAI response or stream chunk.
pub fn openai_usage(u: &Value) -> Tokens {
    let cached = u.pointer("/prompt_tokens_details/cached_tokens").and_then(Value::as_u64).unwrap_or(0);
    let prompt = u.get("prompt_tokens").and_then(Value::as_u64).unwrap_or(0);
    Tokens {
        input: prompt.saturating_sub(cached),
        output: u.get("completion_tokens").and_then(Value::as_u64).unwrap_or(0),
        cache_read: cached,
        cache_write: 0,
    }
}

/// Usage of a non-streaming Anthropic response.
pub fn anthropic_usage(v: &Value) -> Tokens {
    let u = v.get("usage").cloned().unwrap_or(json!({}));
    let g = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
    Tokens { input: g("input_tokens"), output: g("output_tokens"), cache_read: g("cache_read_input_tokens"), cache_write: g("cache_creation_input_tokens") }
}
