//! Text formatting shared by the CLI, the plain dashboard and the TUI.

use crate::store::now;

/// 1234 -> "1.2k", 3_400_000 -> "3.40M".
pub fn human(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1}k", n as f64 / 1e3),
        1_000_000..=999_999_999 => format!("{:.2}M", n as f64 / 1e6),
        _ => format!("{:.2}B", n as f64 / 1e9),
    }
}

/// Local clock time of a unix timestamp; adds the day when it is far off.
pub fn when(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0)
        .map(|d| {
            let local = d.with_timezone(&chrono::Local);
            if ts - now() > 20 * 3600 {
                local.format("%a %d %H:%M").to_string()
            } else {
                local.format("%H:%M").to_string()
            }
        })
        .unwrap_or_default()
}

/// Time since a unix timestamp: "42s", "5m", "3h", "2d".
pub fn ago(ts: i64) -> String {
    let d = (now() - ts).max(0);
    match d {
        0..=59 => format!("{d}s"),
        60..=3599 => format!("{}m", d / 60),
        3600..=86399 => format!("{}h", d / 3600),
        _ => format!("{}d", d / 86400),
    }
}

/// Progress bar for a share in 0.0-1.0.
pub fn bar(f: f64, width: usize) -> String {
    let f = f.clamp(0.0, 1.0);
    let filled = (f * width as f64).round() as usize;
    format!("{}{}", "█".repeat(filled), "░".repeat(width - filled))
}

/// Cut to `n` characters with an ellipsis.
pub fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(n.saturating_sub(1)).collect();
        t.push('…');
        t
    }
}

/// Hides a secret: "sk-ant…ijkl". References (env:, keychain:) are shown as is.
pub fn mask(secret: &str) -> String {
    if secret.starts_with("env:") || secret.starts_with("keychain:") {
        return secret.to_string();
    }
    let n = secret.chars().count();
    if n <= 10 {
        return "****".into();
    }
    let head: String = secret.chars().take(6).collect();
    let tail: String = secret.chars().skip(n - 4).collect();
    format!("{head}…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formats() {
        assert_eq!(human(999), "999");
        assert_eq!(human(1234), "1.2k");
        assert_eq!(human(3_400_000), "3.40M");
        assert_eq!(bar(0.5, 4), "██░░");
        assert_eq!(truncate("abcdef", 4), "abc…");
        assert_eq!(mask("sk-ant-api03-abcdefghijkl"), "sk-ant…ijkl");
        assert_eq!(mask("env:FOO"), "env:FOO");
    }
}
