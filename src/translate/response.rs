//! Non-streaming OpenAI response -> Anthropic message, plus helpers the
//! stream converter shares.

use serde_json::{json, Value};

use super::usage::{openai_usage, Tokens};

pub(super) fn stop_reason(finish: Option<&str>) -> &'static str {
    match finish {
        Some("length") => "max_tokens",
        Some("tool_calls") | Some("function_call") => "tool_use",
        _ => "end_turn",
    }
}

pub(super) fn new_id() -> String {
    format!("msg_llmx_{}", uuid::Uuid::new_v4().simple())
}

/// Non-streaming OpenAI response -> Anthropic message.
pub fn response_from_openai(resp: &Value, model: &str) -> (Value, Tokens) {
    let choice = resp.pointer("/choices/0").cloned().unwrap_or(json!({}));
    let msg = choice.get("message").cloned().unwrap_or(json!({}));
    let mut content = vec![];
    if let Some(t) = msg.get("content").and_then(Value::as_str) {
        if !t.is_empty() {
            content.push(json!({"type": "text", "text": t}));
        }
    }
    for c in msg.get("tool_calls").and_then(Value::as_array).into_iter().flatten() {
        let args = c.pointer("/function/arguments").and_then(Value::as_str).unwrap_or("{}");
        content.push(json!({
            "type": "tool_use",
            "id": c.get("id").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| format!("toolu_{}", uuid::Uuid::new_v4().simple())),
            "name": c.pointer("/function/name").cloned().unwrap_or(Value::Null),
            "input": serde_json::from_str::<Value>(args).unwrap_or(json!({})),
        }));
    }
    let tokens = openai_usage(resp.get("usage").unwrap_or(&json!({})));
    let out = json!({
        "id": new_id(),
        "type": "message",
        "role": "assistant",
        "model": model,
        "content": content,
        "stop_reason": stop_reason(choice.get("finish_reason").and_then(Value::as_str)),
        "stop_sequence": null,
        "usage": {"input_tokens": tokens.input, "output_tokens": tokens.output, "cache_read_input_tokens": tokens.cache_read},
    });
    (out, tokens)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn non_stream_response() {
        let r = json!({"choices": [{"message": {"content": "hey", "tool_calls": [{"id": "c1", "function": {"name": "Read", "arguments": "{\"a\":2}"}}]}, "finish_reason": "tool_calls"}],
                       "usage": {"prompt_tokens": 50, "completion_tokens": 7, "prompt_tokens_details": {"cached_tokens": 20}}});
        let (a, t) = response_from_openai(&r, "m");
        assert_eq!(a["stop_reason"], "tool_use");
        assert_eq!(a["content"][1]["input"]["a"], 2);
        assert_eq!(t, Tokens { input: 30, output: 7, cache_read: 20, cache_write: 0 });
    }

}
