//! Anthropic request body -> OpenAI chat.completions body.

use serde_json::{json, Map, Value};

fn text_of(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|b| match b.get("type").and_then(Value::as_str) {
                Some("text") => b.get("text").and_then(Value::as_str).map(str::to_string),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn image_part(b: &Value) -> Option<Value> {
    let src = b.get("source")?;
    let url = match src.get("type").and_then(Value::as_str)? {
        "base64" => format!(
            "data:{};base64,{}",
            src.get("media_type").and_then(Value::as_str).unwrap_or("image/png"),
            src.get("data").and_then(Value::as_str)?
        ),
        "url" => src.get("url").and_then(Value::as_str)?.to_string(),
        _ => return None,
    };
    Some(json!({"type": "image_url", "image_url": {"url": url}}))
}

/// Anthropic request body -> OpenAI chat.completions body.
pub fn request_to_openai(body: &Value, model: &str) -> Value {
    let mut msgs: Vec<Value> = vec![];
    if let Some(sys) = body.get("system") {
        let t = text_of(sys);
        if !t.is_empty() {
            msgs.push(json!({"role": "system", "content": t}));
        }
    }
    for m in body.get("messages").and_then(Value::as_array).into_iter().flatten() {
        let role = m.get("role").and_then(Value::as_str).unwrap_or("user");
        let content = m.get("content").cloned().unwrap_or(Value::Null);
        let blocks: Vec<Value> = match content {
            Value::String(s) => vec![json!({"type": "text", "text": s})],
            Value::Array(a) => a,
            _ => vec![],
        };
        if role == "assistant" {
            let mut text = String::new();
            let mut calls = vec![];
            for b in &blocks {
                match b.get("type").and_then(Value::as_str) {
                    Some("text") => text.push_str(b.get("text").and_then(Value::as_str).unwrap_or("")),
                    Some("tool_use") => calls.push(json!({
                        "id": b.get("id").cloned().unwrap_or(Value::Null),
                        "type": "function",
                        "function": {
                            "name": b.get("name").cloned().unwrap_or(Value::Null),
                            "arguments": serde_json::to_string(b.get("input").unwrap_or(&json!({}))).unwrap_or_else(|_| "{}".into()),
                        }
                    })),
                    _ => {} // thinking, server tool blocks: not portable
                }
            }
            let mut o = Map::new();
            o.insert("role".into(), json!("assistant"));
            o.insert("content".into(), if text.is_empty() { Value::Null } else { json!(text) });
            if !calls.is_empty() {
                o.insert("tool_calls".into(), json!(calls));
            }
            msgs.push(Value::Object(o));
        } else {
            let mut parts: Vec<Value> = vec![];
            let mut has_image = false;
            for b in &blocks {
                match b.get("type").and_then(Value::as_str) {
                    Some("tool_result") => {
                        let mut t = text_of(b.get("content").unwrap_or(&Value::Null));
                        if b.get("is_error").and_then(Value::as_bool) == Some(true) {
                            t = format!("[error] {t}");
                        }
                        msgs.push(json!({
                            "role": "tool",
                            "tool_call_id": b.get("tool_use_id").cloned().unwrap_or(Value::Null),
                            "content": t,
                        }));
                    }
                    Some("text") => parts.push(json!({"type": "text", "text": b.get("text").cloned().unwrap_or(json!(""))})),
                    Some("image") => {
                        if let Some(p) = image_part(b) {
                            has_image = true;
                            parts.push(p);
                        }
                    }
                    Some("document") => parts.push(json!({"type": "text", "text": "[document omitted]"})),
                    _ => {}
                }
            }
            if !parts.is_empty() {
                let content = if has_image {
                    json!(parts)
                } else {
                    json!(parts.iter().filter_map(|p| p.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n"))
                };
                msgs.push(json!({"role": "user", "content": content}));
            }
        }
    }

    let mut out = Map::new();
    out.insert("model".into(), json!(model));
    out.insert("messages".into(), json!(msgs));
    if let Some(v) = body.get("max_tokens") {
        out.insert("max_tokens".into(), v.clone());
    }
    for k in ["temperature", "top_p"] {
        if let Some(v) = body.get(k) {
            out.insert(k.into(), v.clone());
        }
    }
    if let Some(v) = body.get("stop_sequences") {
        out.insert("stop".into(), v.clone());
    }
    let stream = body.get("stream").and_then(Value::as_bool).unwrap_or(false);
    out.insert("stream".into(), json!(stream));
    if stream {
        out.insert("stream_options".into(), json!({"include_usage": true}));
    }
    let tools: Vec<Value> = body
        .get("tools")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|t| t.get("input_schema").is_some()) // server tools (web_search, advisor...) are Anthropic-only
        .map(|t| {
            json!({"type": "function", "function": {
                "name": t.get("name").cloned().unwrap_or(Value::Null),
                "description": t.get("description").cloned().unwrap_or(json!("")),
                "parameters": t.get("input_schema").cloned().unwrap_or(json!({"type":"object"})),
            }})
        })
        .collect();
    if !tools.is_empty() {
        out.insert("tools".into(), json!(tools));
        if let Some(tc) = body.get("tool_choice") {
            let v = match tc.get("type").and_then(Value::as_str) {
                Some("any") => json!("required"),
                Some("none") => json!("none"),
                Some("tool") => json!({"type": "function", "function": {"name": tc.get("name").cloned().unwrap_or(Value::Null)}}),
                _ => json!("auto"),
            };
            out.insert("tool_choice".into(), v);
        }
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn request_conversion() {
        let body = json!({
            "model": "claude-opus-5-5", "max_tokens": 100, "stream": true,
            "system": [{"type": "text", "text": "be brief", "cache_control": {"type": "ephemeral"}}],
            "thinking": {"type": "enabled", "budget_tokens": 1000},
            "tools": [
                {"name": "Read", "description": "read", "input_schema": {"type": "object"}},
                {"type": "web_search_20250305", "name": "web_search"}
            ],
            "messages": [
                {"role": "user", "content": "hi"},
                {"role": "assistant", "content": [
                    {"type": "thinking", "thinking": "x", "signature": "s"},
                    {"type": "text", "text": "reading"},
                    {"type": "tool_use", "id": "t1", "name": "Read", "input": {"p": 1}}]},
                {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1", "content": [{"type": "text", "text": "ok"}]}, {"type": "text", "text": "go on"}]}
            ]
        });
        let o = request_to_openai(&body, "gpt-x");
        assert_eq!(o["model"], "gpt-x");
        assert!(o.get("thinking").is_none());
        let m = o["messages"].as_array().unwrap();
        assert_eq!(m[0], json!({"role": "system", "content": "be brief"}));
        assert_eq!(m[2]["tool_calls"][0]["function"]["arguments"], "{\"p\":1}");
        assert_eq!(m[3], json!({"role": "tool", "tool_call_id": "t1", "content": "ok"}));
        assert_eq!(m[4]["content"], "go on");
        assert_eq!(o["tools"].as_array().unwrap().len(), 1);
        assert_eq!(o["stream_options"]["include_usage"], true);
    }

}
