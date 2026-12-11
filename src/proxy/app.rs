//! Shared proxy state: config (reloaded when the file changes), store,
//! HTTP client, resolved secrets.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use anyhow::Result;

use crate::config::{Config, Key};
use crate::store::Store;

pub struct App {
    cfg: Mutex<(Option<SystemTime>, Arc<Config>)>,
    pub store: Store,
    pub client: reqwest::Client,
    secrets: Mutex<HashMap<String, String>>,
}

impl App {
    pub fn new(cfg: Config, store: Store) -> Result<Arc<Self>> {
        let client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(20))
            .read_timeout(std::time::Duration::from_secs(cfg.server.upstream_timeout_secs))
            .build()?;
        Ok(Arc::new(Self { cfg: Mutex::new((mtime(), Arc::new(cfg))), store, client, secrets: Mutex::new(HashMap::new()) }))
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
