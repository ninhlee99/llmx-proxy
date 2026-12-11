//! Holding requests while this machine is offline (lid closed, Wi-Fi
//! switching, no network): a request that reached no upstream at all waits
//! for the network and is sent again, instead of failing the agent's turn.
//!
//! Offline is told apart from one provider being down: a pass over the
//! candidates that got no HTTP answer from anyone, only network errors.
//! Accounts are not cooled down for it, so other requests are not told
//! "every account is limited" when the network comes back.

use std::time::{Duration, Instant};

use tokio::sync::watch;

/// A send that failed below HTTP: DNS, connect, reset, timeout.
pub fn is_network(e: &reqwest::Error) -> bool {
    !e.is_builder() && (e.is_connect() || e.is_timeout() || e.is_request())
}

pub enum SendError {
    /// No HTTP answer because of the network: wait for it and try again.
    Network(String),
    Other(reqwest::Error),
}

/// Send, giving up early when the network is reset (the machine woke from
/// sleep): the connection the request went out on is dead and would only
/// hang until the read timeout.
pub async fn send(req: reqwest::RequestBuilder, mut reset: watch::Receiver<u64>) -> Result<reqwest::Response, SendError> {
    tokio::select! {
        r = req.send() => r.map_err(|e| if is_network(&e) { SendError::Network(e.to_string()) } else { SendError::Other(e) }),
        Ok(()) = reset.changed() => Err(SendError::Network("network reset (machine woke from sleep)".into())),
    }
}

/// Waits between attempts: 1s, 2s, 4s, then every 10s.
const STEPS: [u64; 4] = [1, 2, 4, 10];

pub struct Hold {
    /// Monotonic: on macOS it does not advance while the machine sleeps, so
    /// a closed lid does not use up the limit.
    started: Option<Instant>,
    max: Option<Duration>,
    tries: usize,
    what: String,
}

impl Hold {
    /// `max_secs` 0 = wait as long as it takes.
    pub fn new(max_secs: u64, what: impl Into<String>) -> Self {
        Self { started: None, max: (max_secs > 0).then(|| Duration::from_secs(max_secs)), tries: 0, what: what.into() }
    }

    /// Sleep before the next attempt; false once the limit is used up.
    pub async fn wait(&mut self, err: &str) -> bool {
        let started = *self.started.get_or_insert_with(Instant::now);
        if self.max.is_some_and(|m| started.elapsed() >= m) {
            eprintln!("llmx: {} still offline, giving up: {err}", self.what);
            return false;
        }
        if self.tries == 0 {
            eprintln!("llmx: {} offline, waiting for the network: {err}", self.what);
        }
        tokio::time::sleep(Duration::from_secs(STEPS[self.tries.min(STEPS.len() - 1)])).await;
        self.tries += 1;
        true
    }

    /// Log once when a held request goes through.
    pub fn resumed(&self) {
        if let Some(s) = self.started {
            eprintln!("llmx: {} back online after {}s", self.what, s.elapsed().as_secs());
        }
    }
}

/// How often the wake watcher looks at the clock.
const TICK: Duration = Duration::from_secs(5);
/// A gap this much longer than a tick means the process was paused: the
/// machine slept (lid closed). Clock corrections (NTP) are far smaller.
const SLEPT: Duration = Duration::from_secs(30);

/// Did the machine sleep between two ticks? Wall time keeps going while
/// asleep; the process does not, so the ticks come late (or in a burst).
pub fn slept(prev: std::time::SystemTime, now: std::time::SystemTime) -> Option<Duration> {
    now.duration_since(prev).ok().filter(|gap| *gap > TICK + SLEPT)
}

/// Watch for the machine waking from sleep and reset the network then:
/// connections opened before sleeping are dead, and waiting on them would
/// stall a session for minutes.
pub async fn watch_wake(app: std::sync::Arc<super::App>) {
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut prev = std::time::SystemTime::now();
    loop {
        tick.tick().await;
        let now = std::time::SystemTime::now();
        if let Some(gap) = slept(prev, now) {
            eprintln!("llmx: woke after ~{}s asleep: resetting upstream connections", gap.as_secs());
            app.network_reset();
        }
        prev = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    #[test]
    fn sleep_is_told_from_ticks_and_clock_corrections() {
        let t = SystemTime::now();
        let at = |s: u64| t + Duration::from_secs(s);
        assert_eq!(slept(t, at(5)), None, "a normal tick");
        assert_eq!(slept(t, at(20)), None, "a slow tick / small NTP jump");
        assert_eq!(slept(t, at(120)), Some(Duration::from_secs(120)), "lid closed for 2 min");
        assert_eq!(slept(at(60), t), None, "clock set back");
    }
}
