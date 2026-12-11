//! OpenAI stream chunks -> Anthropic SSE events.

use serde_json::{json, Value};

use super::response::{new_id, stop_reason};
use super::sse::sse;
use super::usage::{openai_usage, Tokens};

#[derive(PartialEq)]
enum Open {
    None,
    Text,
    Tool(u64),
}

/// Turns OpenAI stream chunks into Anthropic SSE events.
pub struct StreamConverter {
    model: String,
    started: bool,
    index: i64,
    open: Open,
    finish: Option<String>,
    pub tokens: Tokens,
    done: bool,
}

impl StreamConverter {
    pub fn new(model: &str) -> Self {
        Self { model: model.into(), started: false, index: -1, open: Open::None, finish: None, tokens: Tokens::default(), done: false }
    }

    fn start(&mut self, out: &mut String) {
        if !self.started {
            self.started = true;
            out.push_str(&sse(
                "message_start",
                &json!({"type": "message_start", "message": {
                    "id": new_id(), "type": "message", "role": "assistant", "model": self.model,
                    "content": [], "stop_reason": null, "stop_sequence": null,
                    "usage": {"input_tokens": 0, "output_tokens": 0}
                }}),
            ));
        }
    }

    fn close(&mut self, out: &mut String) {
        if self.open != Open::None {
            out.push_str(&sse("content_block_stop", &json!({"type": "content_block_stop", "index": self.index})));
            self.open = Open::None;
        }
    }

    /// Feed one parsed `data:` JSON chunk.
    pub fn chunk(&mut self, c: &Value) -> String {
        let mut out = String::new();
        self.start(&mut out);
        if let Some(u) = c.get("usage").filter(|u| !u.is_null()) {
            self.tokens = openai_usage(u);
        }
        let Some(choice) = c.pointer("/choices/0") else { return out };
        let delta = choice.get("delta").cloned().unwrap_or(json!({}));
        if let Some(t) = delta.get("content").and_then(Value::as_str) {
            if !t.is_empty() {
                if self.open != Open::Text {
                    self.close(&mut out);
                    self.index += 1;
                    self.open = Open::Text;
                    out.push_str(&sse(
                        "content_block_start",
                        &json!({"type": "content_block_start", "index": self.index, "content_block": {"type": "text", "text": ""}}),
                    ));
                }
                out.push_str(&sse(
                    "content_block_delta",
                    &json!({"type": "content_block_delta", "index": self.index, "delta": {"type": "text_delta", "text": t}}),
                ));
            }
        }
        for tc in delta.get("tool_calls").and_then(Value::as_array).into_iter().flatten() {
            let i = tc.get("index").and_then(Value::as_u64).unwrap_or(0);
            let is_new = tc.get("id").and_then(Value::as_str).is_some() || self.open != Open::Tool(i);
            if is_new && self.open != Open::Tool(i) {
                self.close(&mut out);
                self.index += 1;
                self.open = Open::Tool(i);
                let id = tc.get("id").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| format!("toolu_{}", uuid::Uuid::new_v4().simple()));
                out.push_str(&sse(
                    "content_block_start",
                    &json!({"type": "content_block_start", "index": self.index, "content_block": {
                        "type": "tool_use", "id": id, "name": tc.pointer("/function/name").cloned().unwrap_or(json!("")), "input": {}
                    }}),
                ));
            }
            if let Some(a) = tc.pointer("/function/arguments").and_then(Value::as_str) {
                if !a.is_empty() {
                    out.push_str(&sse(
                        "content_block_delta",
                        &json!({"type": "content_block_delta", "index": self.index, "delta": {"type": "input_json_delta", "partial_json": a}}),
                    ));
                }
            }
        }
        if let Some(f) = choice.get("finish_reason").and_then(Value::as_str) {
            self.finish = Some(f.to_string());
        }
        out
    }

    pub fn finish(&mut self) -> String {
        let mut out = String::new();
        if self.done {
            return out;
        }
        self.done = true;
        self.start(&mut out);
        self.close(&mut out);
        out.push_str(&sse(
            "message_delta",
            &json!({"type": "message_delta",
                "delta": {"stop_reason": stop_reason(self.finish.as_deref()), "stop_sequence": null},
                "usage": {"input_tokens": self.tokens.input, "output_tokens": self.tokens.output, "cache_read_input_tokens": self.tokens.cache_read}}),
        ));
        out.push_str(&sse("message_stop", &json!({"type": "message_stop"})));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stream_conversion() {
        let mut c = StreamConverter::new("m");
        let chunks = [
            json!({"choices": [{"delta": {"content": "Hel"}}]}),
            json!({"choices": [{"delta": {"content": "lo"}}]}),
            json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "c1", "function": {"name": "Read", "arguments": ""}}]}}]}),
            json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "function": {"arguments": "{\"a\":"}}]}}]}),
            json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "function": {"arguments": "1}"}}]}, "finish_reason": "tool_calls"}]}),
            json!({"choices": [], "usage": {"prompt_tokens": 12, "completion_tokens": 9}}),
        ];
        let mut out = String::new();
        for ch in &chunks {
            out.push_str(&c.chunk(ch));
        }
        out.push_str(&c.finish());
        let events: Vec<Value> = out
            .lines()
            .filter_map(|l| l.strip_prefix("data: "))
            .map(|d| serde_json::from_str(d).unwrap())
            .collect();
        let types: Vec<&str> = events.iter().map(|e| e["type"].as_str().unwrap()).collect();
        assert_eq!(
            types,
            ["message_start", "content_block_start", "content_block_delta", "content_block_delta", "content_block_stop",
             "content_block_start", "content_block_delta", "content_block_delta", "content_block_stop", "message_delta", "message_stop"]
        );
        assert_eq!(events[5]["content_block"]["name"], "Read");
        assert_eq!(events[5]["index"], 1);
        assert_eq!(events[9]["delta"]["stop_reason"], "tool_use");
        assert_eq!(events[9]["usage"]["output_tokens"], 9);
        assert_eq!(c.tokens.input, 12);
    }

}
