//! Server-sent events: framing, line splitting, and usage sniffing on an
//! Anthropic stream that is passed through untouched.

use serde_json::Value;

use super::usage::Tokens;

pub fn sse(event: &str, data: &Value) -> String {
    format!("event: {event}\ndata: {data}\n\n")
}

/// Splits a byte stream into complete lines.
#[derive(Default)]
pub struct LineBuf {
    buf: Vec<u8>,
}
impl LineBuf {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        self.buf.extend_from_slice(bytes);
        let mut lines = vec![];
        while let Some(pos) = self.buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=pos).collect();
            lines.push(String::from_utf8_lossy(&line).trim_end_matches(['\r', '\n']).to_string());
        }
        lines
    }
}

/// Watches an Anthropic SSE stream (passed through untouched) for usage.
#[derive(Default)]
pub struct UsageSniffer {
    lines: LineBuf,
    pub tokens: Tokens,
    pub model: Option<String>,
}
impl UsageSniffer {
    pub fn push(&mut self, bytes: &[u8]) {
        for line in self.lines.push(bytes) {
            let Some(data) = line.strip_prefix("data:") else { continue };
            let Ok(v) = serde_json::from_str::<Value>(data.trim()) else { continue };
            match v.get("type").and_then(Value::as_str) {
                Some("message_start") => {
                    if let Some(m) = v.pointer("/message/model").and_then(Value::as_str) {
                        self.model = Some(m.into());
                    }
                    if let Some(u) = v.pointer("/message/usage") {
                        self.apply(u);
                    }
                }
                Some("message_delta") => {
                    if let Some(u) = v.get("usage") {
                        self.apply(u);
                    }
                }
                _ => {}
            }
        }
    }
    fn apply(&mut self, u: &Value) {
        let g = |k: &str| u.get(k).and_then(Value::as_u64);
        if let Some(x) = g("input_tokens") {
            self.tokens.input = self.tokens.input.max(x);
        }
        if let Some(x) = g("output_tokens") {
            self.tokens.output = self.tokens.output.max(x);
        }
        if let Some(x) = g("cache_read_input_tokens") {
            self.tokens.cache_read = self.tokens.cache_read.max(x);
        }
        if let Some(x) = g("cache_creation_input_tokens") {
            self.tokens.cache_write = self.tokens.cache_write.max(x);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sniff_anthropic_stream() {
        let mut s = UsageSniffer::default();
        let raw = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"model\":\"claude-x\",\"usage\":{\"input_tokens\":10,\"cache_read_input_tokens\":500,\"output_tokens\":1}}}\n\nevent: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":42}}\n\n";
        let (a, b) = raw.as_bytes().split_at(37); // split mid-line
        s.push(a);
        s.push(b);
        assert_eq!(s.tokens, Tokens { input: 10, output: 42, cache_read: 500, cache_write: 0 });
        assert_eq!(s.model.as_deref(), Some("claude-x"));
    }
}
