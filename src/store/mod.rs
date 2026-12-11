use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

pub mod keys;

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

#[derive(Clone)]
pub struct Store {
    conn: Arc<Mutex<Connection>>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Usage {
    pub provider: String,
    pub account: String,
    pub model: String,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub status: u16,
    pub origin: String,
    pub latency_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Cooldown {
    pub provider: String,
    pub account: String,
    pub until: i64,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelRow {
    pub provider: String,
    pub account: String,
    pub model: String,
    pub requests: u64,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub last_used: i64,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS usage(
               id INTEGER PRIMARY KEY, ts INTEGER NOT NULL, provider TEXT NOT NULL,
               account TEXT NOT NULL, model TEXT NOT NULL, input INTEGER, output INTEGER,
               cache_read INTEGER, cache_write INTEGER, status INTEGER, origin TEXT, latency_ms INTEGER);
             CREATE INDEX IF NOT EXISTS usage_ts ON usage(ts);
             CREATE TABLE IF NOT EXISTS cooldown(
               provider TEXT NOT NULL, account TEXT NOT NULL, until INTEGER NOT NULL, reason TEXT,
               PRIMARY KEY(provider, account));
             CREATE TABLE IF NOT EXISTS ratelimit(
               provider TEXT NOT NULL, account TEXT NOT NULL, name TEXT NOT NULL, value TEXT, ts INTEGER,
               PRIMARY KEY(provider, account, name));
             CREATE TABLE IF NOT EXISTS kv(k TEXT PRIMARY KEY, v TEXT, ts INTEGER);",
        )?;
        Ok(Self { conn: Arc::new(Mutex::new(conn)) })
    }

    pub fn open_default() -> Result<Self> {
        crate::paths::ensure_root()?;
        Self::open(&crate::paths::db_file())
    }

    fn c(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn record(&self, u: &Usage) -> Result<()> {
        self.c().execute(
            "INSERT INTO usage(ts,provider,account,model,input,output,cache_read,cache_write,status,origin,latency_ms)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                now(), u.provider, u.account, u.model, u.input as i64, u.output as i64,
                u.cache_read as i64, u.cache_write as i64, u.status as i64, u.origin, u.latency_ms as i64
            ],
        )?;
        Ok(())
    }

    /// (tokens, requests) since `since` for provider/account.
    pub fn totals(&self, provider: &str, account: &str, since: i64) -> Result<(u64, u64)> {
        let r = self.c().query_row(
            "SELECT COALESCE(SUM(input+output+cache_write),0), COUNT(*) FROM usage
             WHERE provider=?1 AND account=?2 AND ts>=?3 AND status<400",
            params![provider, account, since],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64)),
        )?;
        Ok(r)
    }

    pub fn set_cooldown(&self, provider: &str, account: &str, until: i64, reason: &str) -> Result<()> {
        self.c().execute(
            "INSERT INTO cooldown(provider,account,until,reason) VALUES(?1,?2,?3,?4)
             ON CONFLICT(provider,account) DO UPDATE SET until=MAX(until, excluded.until), reason=excluded.reason",
            params![provider, account, until, reason],
        )?;
        Ok(())
    }

    pub fn cooldown(&self, provider: &str, account: &str) -> Result<Option<Cooldown>> {
        let r = self
            .c()
            .query_row(
                "SELECT until, reason FROM cooldown WHERE provider=?1 AND account=?2 AND until>?3",
                params![provider, account, now()],
                |r| {
                    Ok(Cooldown {
                        provider: provider.into(),
                        account: account.into(),
                        until: r.get(0)?,
                        reason: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    })
                },
            )
            .optional()?;
        Ok(r)
    }

    pub fn cooldowns(&self) -> Result<Vec<Cooldown>> {
        let c = self.c();
        let mut st = c.prepare("SELECT provider,account,until,reason FROM cooldown WHERE until>?1 ORDER BY until")?;
        let rows = st
            .query_map(params![now()], |r| {
                Ok(Cooldown {
                    provider: r.get(0)?,
                    account: r.get(1)?,
                    until: r.get(2)?,
                    reason: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn clear_cooldown(&self, provider: Option<&str>, account: Option<&str>) -> Result<usize> {
        let n = match (provider, account) {
            (Some(p), Some(a)) => self.c().execute("DELETE FROM cooldown WHERE provider=?1 AND account=?2", params![p, a])?,
            (Some(p), None) => self.c().execute("DELETE FROM cooldown WHERE provider=?1", params![p])?,
            _ => self.c().execute("DELETE FROM cooldown", [])?,
        };
        Ok(n)
    }

    pub fn set_ratelimit(&self, provider: &str, account: &str, name: &str, value: &str) -> Result<()> {
        self.c().execute(
            "INSERT INTO ratelimit(provider,account,name,value,ts) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(provider,account,name) DO UPDATE SET value=excluded.value, ts=excluded.ts",
            params![provider, account, name, value, now()],
        )?;
        Ok(())
    }

    /// Forget what was seen for an account (a new token may be another login).
    pub fn clear_ratelimits(&self, provider: &str, account: &str) -> Result<()> {
        self.c().execute("DELETE FROM ratelimit WHERE provider=?1 AND account=?2", params![provider, account])?;
        Ok(())
    }

    pub fn ratelimits(&self, provider: &str, account: &str) -> Result<Vec<(String, String, i64)>> {
        let c = self.c();
        let mut st = c.prepare("SELECT name,value,ts FROM ratelimit WHERE provider=?1 AND account=?2 ORDER BY name")?;
        let rows = st
            .query_map(params![provider, account], |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default(), r.get(2)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn kv_set(&self, k: &str, v: &str) -> Result<()> {
        self.c().execute(
            "INSERT INTO kv(k,v,ts) VALUES(?1,?2,?3) ON CONFLICT(k) DO UPDATE SET v=excluded.v, ts=excluded.ts",
            params![k, v, now()],
        )?;
        Ok(())
    }

    /// Value and the time it was written.
    pub fn kv_get(&self, k: &str) -> Result<Option<(String, i64)>> {
        Ok(self
            .c()
            .query_row("SELECT v, ts FROM kv WHERE k=?1", params![k], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?)
    }

    /// Per (provider, account, model) totals since `since`.
    pub fn model_rows(&self, since: i64) -> Result<Vec<ModelRow>> {
        let c = self.c();
        let mut st = c.prepare(
            "SELECT provider, account, model, COUNT(*),
                    COALESCE(SUM(input),0), COALESCE(SUM(output),0), COALESCE(SUM(cache_read),0),
                    COALESCE(SUM(cache_write),0), MAX(ts)
             FROM usage WHERE ts>=?1 AND status<400 GROUP BY provider, account, model
             ORDER BY provider, account, SUM(input+output) DESC",
        )?;
        let rows = st
            .query_map(params![since], |r| {
                Ok(ModelRow {
                    provider: r.get(0)?,
                    account: r.get(1)?,
                    model: r.get(2)?,
                    requests: r.get::<_, i64>(3)? as u64,
                    input: r.get::<_, i64>(4)? as u64,
                    output: r.get::<_, i64>(5)? as u64,
                    cache_read: r.get::<_, i64>(6)? as u64,
                    cache_write: r.get::<_, i64>(7)? as u64,
                    last_used: r.get(8)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cooldown_and_totals() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(&d.path().join("t.db")).unwrap();
        s.record(&Usage { provider: "p".into(), account: "a".into(), model: "m".into(), input: 10, output: 5, status: 200, ..Default::default() }).unwrap();
        s.record(&Usage { provider: "p".into(), account: "a".into(), model: "m".into(), input: 99, status: 429, ..Default::default() }).unwrap();
        assert_eq!(s.totals("p", "a", 0).unwrap(), (15, 1));
        assert!(s.cooldown("p", "a").unwrap().is_none());
        s.set_cooldown("p", "a", now() + 60, "429").unwrap();
        assert!(s.cooldown("p", "a").unwrap().is_some());
        s.set_cooldown("p", "a", now() - 1, "older").unwrap(); // never shortens
        assert!(s.cooldown("p", "a").unwrap().is_some());
        let rows = s.model_rows(0).unwrap();
        assert_eq!(rows[0].requests, 1, "failed requests are not usage");
    }
}
