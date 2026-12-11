//! Names of the kv entries several modules share (proxy, stats, accounts, hook).

/// The account currently in use for a subscription provider.
pub fn active(provider: &str) -> String {
    format!("active:{provider}")
}

/// Task tier the prompt hook set for one Claude Code session.
pub fn tier(session: &str) -> String {
    format!("tier:{session}")
}

/// Task tier of the most recent prompt, any session.
pub const TIER_LAST: &str = "tier:last";

/// How long `TIER_LAST` stays meaningful, in seconds.
pub const TIER_LAST_TTL: i64 = 1800;

/// Active login profile of an agent CLI (codex, gemini, agy, opencode, cursor).
pub fn profile(tool: &str) -> String {
    format!("profile:{tool}")
}

/// Limit errors in a row for one key, with no reset time given (backoff).
pub fn strikes(provider: &str, account: &str) -> String {
    format!("strikes:{provider}:{account}")
}
