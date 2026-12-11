//! Usage rows: one per upstream call, written when the response ends
//! (or the client goes away).

use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::origin::Origin;
use super::routing::Candidate;
use crate::store::{Store, Usage};
use crate::translate::Tokens;

pub fn usage_row(c: &Candidate, model: &str, status: u16, origin: &Origin, started: Instant) -> Usage {
    Usage {
        provider: c.provider.name.clone(),
        account: c.account.clone(),
        model: model.to_string(),
        status,
        origin: origin.label(),
        latency_ms: started.elapsed().as_millis() as u64,
        ..Default::default()
    }
}

/// Holds a usage row and the token counts a stream fills in; writes the row
/// when dropped, so a finished, failed or abandoned stream is counted once.
pub struct Recorder {
    store: Store,
    usage: Usage,
    pub tokens: Arc<Mutex<Tokens>>,
}

impl Recorder {
    pub fn new(store: &Store, usage: Usage) -> Self {
        Self { store: store.clone(), usage, tokens: Arc::new(Mutex::new(Tokens::default())) }
    }
    pub fn set(&self, t: Tokens) {
        *self.tokens.lock().unwrap() = t;
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let t = *self.tokens.lock().unwrap();
        self.usage.input = t.input;
        self.usage.output = t.output;
        self.usage.cache_read = t.cache_read;
        self.usage.cache_write = t.cache_write;
        let _ = self.store.record(&self.usage);
    }
}
