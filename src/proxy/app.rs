//! Shared proxy state: config (reloaded when the file changes), store,
//! HTTP client, resolved secrets.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use anyhow::Result;
use tokio::sync::watch;

use crate::config::{Config, Key};
use crate::store::Store;

pub struct App {
    cfg: Mutex<(Option<SystemTime>, Arc<Config>)>,
    pub store: Store,
    client: Mutex<reqwest::Client>,
    /// Bumped when the network under open connections is gone (the machine
    /// woke from sleep): streams in flight are cut, see `pipe::cut_on_reset`.
    reset: watch::Sender<u64>,
    secrets: Mutex<HashMap<String, String>>,
}

/// Keepalives find a connection that died while the network changed in
/// seconds, not after the read timeout, so the request is sent again on a
/// fresh one (see offline.rs).
fn build_client(cfg: &Config) -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .pool_idle_timeout(Duration::from_secs(60))
        .tcp_keepalive(Duration::from_secs(15))
        .tcp_keepalive_interval(Duration::from_secs(5))
        .tcp_keepalive_retries(3u32)
        .http2_keep_alive_interval(Duration::from_secs(15))
        .http2_keep_alive_timeout(Duration::from_secs(10))
        .http2_keep_alive_while_idle(true)
        .read_timeout(Duration::from_secs(cfg.server.upstream_timeout_secs))
        .build()?)
}

impl App {
    pub fn new(cfg: Config, store: Store) -> Result<Arc<Self>> {
        let client = Mutex::new(build_client(&cfg)?);
        Ok(Arc::new(Self {
            cfg: Mutex::new((mtime(), Arc::new(cfg))),
            store,
            client,
            reset: watch::Sender::new(0),
            secrets: Mutex::new(HashMap::new()),
        }))
    }

    /// The HTTP client for upstream calls (cheap to clone).
    pub fn client(&self) -> reqwest::Client {
        self.client.lock().unwrap().clone()
    }

    /// The network under every open connection is gone (machine woke from
    /// sleep): cut streams in flight so their callers retry, and drop pooled
    /// connections so the retry opens a fresh one instead of hanging on a dead one.
    pub fn network_reset(&self) {
        match build_client(&self.config()) {
            Ok(c) => *self.client.lock().unwrap() = c,
            Err(e) => eprintln!("llmx: new HTTP client failed, keeping the old one: {e:#}"),
        }
        self.reset.send_modify(|n| *n += 1);
    }

    /// Fires on the next `network_reset` (not on earlier ones).
    pub fn reset_signal(&self) -> watch::Receiver<u64> {
        self.reset.subscribe()
    }

    /// Current config; a changed file is picked up without a restart.
    pub fn config(&self) -> Arc<Config> {
        let mut g = self.cfg.lock().unwrap();
        let m = mtime();
        if m.is_some() && m != g.0 {
            match Config::load() {
                Ok(c) => {
                    *g = (m, Arc::new(c));
                    self.secrets.lock().unwrap().clear();
                }
                Err(e) => eprintln!("llmx: config reload failed, keeping the old one: {e:#}"),
            }
        }
        g.1.clone()
    }

    /// The key's secret, resolved once (Keychain / env) and cached.
    pub fn secret(&self, k: &Key) -> Result<String> {
        if let Some(v) = self.secrets.lock().unwrap().get(&k.key) {
            return Ok(v.clone());
        }
        let v = k.resolve()?;
        self.secrets.lock().unwrap().insert(k.key.clone(), v.clone());
        Ok(v)
    }
}

fn mtime() -> Option<SystemTime> {
    std::fs::metadata(crate::paths::config_file()).and_then(|m| m.modified()).ok()
}
