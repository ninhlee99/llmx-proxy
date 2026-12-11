//! Is the proxy up? A raw GET /llmx/health, no HTTP client needed.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use crate::config::Config;

pub fn base_url(cfg: &Config) -> String {
    let l = &cfg.server.listen;
    let l = l.replace("0.0.0.0", "127.0.0.1");
    format!("http://{l}")
}

/// GET /llmx/health with a short timeout, no HTTP client needed.
pub fn healthy(cfg: &Config) -> bool {
    let addr = cfg.server.listen.replace("0.0.0.0", "127.0.0.1");
    let Ok(sock) = addr.parse() else { return false };
    let Ok(mut s) = TcpStream::connect_timeout(&sock, Duration::from_millis(300)) else { return false };
    let _ = s.set_read_timeout(Some(Duration::from_millis(800)));
    if s.write_all(b"GET /llmx/health HTTP/1.1\r\nHost: llmx\r\nConnection: close\r\n\r\n").is_err() {
        return false;
    }
    let mut buf = String::new();
    let _ = s.read_to_string(&mut buf);
    buf.starts_with("HTTP/1.1 200") && buf.contains("\"ok\":true")
}
