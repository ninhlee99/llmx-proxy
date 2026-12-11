//! Streaming an upstream body back to the client while counting tokens.

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use futures::StreamExt;
use serde_json::Value;

use super::forward::copy_response_headers;
use super::record::Recorder;
use crate::translate::{self, LineBuf, StreamConverter, Tokens, UsageSniffer};

fn respond(body: Body, status: StatusCode, headers: &HeaderMap) -> Response {
    let mut r = Response::new(body);
    *r.status_mut() = status;
    copy_response_headers(headers, r.headers_mut());
    r
}

/// Passes bytes through unchanged; `watch` sees each chunk and may report
/// token counts, which the recorder writes when the stream ends.
fn observed(resp: reqwest::Response, rec: Recorder, mut watch: impl FnMut(&[u8]) -> Option<Tokens> + Send + 'static) -> Body {
    let stream = resp.bytes_stream().map(move |chunk| {
        if let Ok(b) = &chunk {
            if let Some(t) = watch(b) {
                rec.set(t);
            }
        }
        chunk
    });
    Body::from_stream(stream)
}

/// Collects a non-streamed JSON body and reads usage once it parses.
fn json_usage(read: fn(&Value) -> Tokens) -> impl FnMut(&[u8]) -> Option<Tokens> {
    let mut whole: Vec<u8> = vec![];
    move |b| {
        whole.extend_from_slice(b);
        serde_json::from_slice::<Value>(&whole).ok().map(|v| read(&v))
    }
}

fn is_sse(h: &HeaderMap) -> bool {
    h.get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|v| v.contains("event-stream"))
}

/// Anthropic upstream -> client, byte for byte.
pub fn anthropic(resp: reqwest::Response, rec: Recorder) -> Response {
    let (status, headers) = (resp.status(), resp.headers().clone());
    let body = if is_sse(&headers) {
        let mut sniff = UsageSniffer::default();
        observed(resp, rec, move |b| {
            sniff.push(b);
            Some(sniff.tokens)
        })
    } else {
        observed(resp, rec, json_usage(translate::anthropic_usage))
    };
    respond(body, status, &headers)
}

/// OpenAI upstream -> client in OpenAI format (external API), unchanged.
pub fn openai(resp: reqwest::Response, rec: Recorder) -> Response {
    let (status, headers) = (resp.status(), resp.headers().clone());
    let body = if is_sse(&headers) {
        let mut lines = LineBuf::default();
        observed(resp, rec, move |b| {
            lines
                .push(b)
                .iter()
                .filter_map(|l| l.strip_prefix("data:"))
                .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
                .filter_map(|v| v.get("usage").filter(|u| !u.is_null()).map(translate::openai_usage))
                .last()
        })
    } else {
        observed(resp, rec, json_usage(|v| translate::openai_usage(v.get("usage").unwrap_or(&Value::Null))))
    };
    respond(body, status, &headers)
}

/// OpenAI stream -> Anthropic SSE (Claude Code failing over to a non-Claude provider).
pub fn openai_as_anthropic(resp: reqwest::Response, model: &str, rec: Recorder) -> Response {
    struct St {
        up: futures::stream::BoxStream<'static, reqwest::Result<Bytes>>,
        lines: LineBuf,
        conv: StreamConverter,
        done: bool,
        rec: Recorder,
    }
    let st = St { up: resp.bytes_stream().boxed(), lines: LineBuf::default(), conv: StreamConverter::new(model), done: false, rec };
    let stream = futures::stream::unfold(st, |mut st| async move {
        if st.done {
            return None;
        }
        loop {
            match st.up.next().await {
                Some(Ok(b)) => {
                    let mut out = String::new();
                    for line in st.lines.push(&b) {
                        let Some(d) = line.strip_prefix("data:").map(str::trim) else { continue };
                        if let Ok(v) = serde_json::from_str::<Value>(d) {
                            out.push_str(&st.conv.chunk(&v));
                        }
                    }
                    st.rec.set(st.conv.tokens);
                    if !out.is_empty() {
                        return Some((Ok::<Bytes, std::io::Error>(Bytes::from(out)), st));
                    }
                }
                Some(Err(e)) => {
                    st.done = true;
                    return Some((Err(std::io::Error::other(e)), st));
                }
                None => {
                    st.done = true;
                    let out = st.conv.finish();
                    st.rec.set(st.conv.tokens);
                    return Some((Ok(Bytes::from(out)), st));
                }
            }
        }
    });
    let mut r = Response::new(Body::from_stream(stream));
    r.headers_mut().insert("content-type", HeaderValue::from_static("text/event-stream"));
    r.headers_mut().insert("cache-control", HeaderValue::from_static("no-cache"));
    r
}
