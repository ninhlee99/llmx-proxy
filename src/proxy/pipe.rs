//! Streaming an upstream body back to the client while counting tokens.

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use futures::{Stream, StreamExt};
use serde_json::Value;
use tokio::sync::watch;

use super::forward::copy_response_headers;
use super::record::Recorder;
use crate::translate::{self, LineBuf, StreamConverter, Tokens, UsageSniffer};

fn respond(body: Body, status: StatusCode, headers: &HeaderMap) -> Response {
    let mut r = Response::new(body);
    *r.status_mut() = status;
    copy_response_headers(headers, r.headers_mut());
    r
}

/// The upstream body, ended with an error when the network is reset (the
/// machine woke from sleep): the connection under it is dead and would only
/// stall. The client sees a cut stream and sends the request again, which
/// waits for the network (offline.rs) instead of hanging on the dead one.
pub fn cut_on_reset<E>(
    up: impl Stream<Item = Result<Bytes, E>> + Send + 'static,
    reset: watch::Receiver<u64>,
) -> impl Stream<Item = std::io::Result<Bytes>> + Send + 'static
where
    E: std::error::Error + Send + Sync + 'static,
{
    futures::stream::unfold((up.boxed(), reset, false), |(mut up, mut reset, done)| async move {
        if done {
            return None;
        }
        tokio::select! {
            chunk = up.next() => chunk.map(|c| (c.map_err(std::io::Error::other), (up, reset, false))),
            Ok(()) = reset.changed() => {
                eprintln!("llmx: network reset, cutting a stream in flight so the client retries");
                Some((Err(std::io::Error::other("llmx: network reset (machine woke from sleep)")), (up, reset, true)))
            }
        }
    })
}

/// Passes bytes through unchanged; `watch` sees each chunk and may report
/// token counts, which the recorder writes when the stream ends.
fn observed(
    resp: reqwest::Response,
    reset: watch::Receiver<u64>,
    rec: Recorder,
    mut watch: impl FnMut(&[u8]) -> Option<Tokens> + Send + 'static,
) -> Body {
    let stream = cut_on_reset(resp.bytes_stream(), reset).map(move |chunk| {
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
pub fn anthropic(resp: reqwest::Response, reset: watch::Receiver<u64>, rec: Recorder) -> Response {
    let (status, headers) = (resp.status(), resp.headers().clone());
    let body = if is_sse(&headers) {
        let mut sniff = UsageSniffer::default();
        observed(resp, reset.clone(), rec, move |b| {
            sniff.push(b);
            Some(sniff.tokens)
        })
    } else {
        observed(resp, reset.clone(), rec, json_usage(translate::anthropic_usage))
    };
    respond(body, status, &headers)
}

/// OpenAI upstream -> client in OpenAI format (/api/v1), unchanged.
pub fn openai(resp: reqwest::Response, reset: watch::Receiver<u64>, rec: Recorder) -> Response {
    let (status, headers) = (resp.status(), resp.headers().clone());
    let body = if is_sse(&headers) {
        let mut lines = LineBuf::default();
        observed(resp, reset.clone(), rec, move |b| {
            lines
                .push(b)
                .iter()
                .filter_map(|l| l.strip_prefix("data:"))
                .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
                .filter_map(|v| v.get("usage").filter(|u| !u.is_null()).map(translate::openai_usage))
                .last()
        })
    } else {
        observed(resp, reset.clone(), rec, json_usage(|v| translate::openai_usage(v.get("usage").unwrap_or(&Value::Null))))
    };
    respond(body, status, &headers)
}

/// OpenAI stream -> Anthropic SSE (Claude Code failing over to a non-Claude provider).
pub fn openai_as_anthropic(resp: reqwest::Response, model: &str, reset: watch::Receiver<u64>, rec: Recorder) -> Response {
    struct St {
        up: futures::stream::BoxStream<'static, std::io::Result<Bytes>>,
        lines: LineBuf,
        conv: StreamConverter,
        done: bool,
        rec: Recorder,
    }
    let st = St { up: cut_on_reset(resp.bytes_stream(), reset).boxed(), lines: LineBuf::default(), conv: StreamConverter::new(model), done: false, rec };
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
                    return Some((Err::<Bytes, std::io::Error>(e), st));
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
