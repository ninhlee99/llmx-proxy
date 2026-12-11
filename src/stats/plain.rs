//! Plain-text rendering of the stats (codex / agy slash commands, pipes,
//! `llmx profiles`).

use super::{Group, Meter, Stats};
use crate::util::fmt::{ago, bar, human, truncate, when};

/// "    5h         ████████░░░░  42%  resets 14:00"
pub fn meter_line(m: &Meter) -> String {
    format!(
        "    {:<10} {} {:>3.0}%{}",
        m.name,
        bar(m.used, 20),
        m.used * 100.0,
        m.reset.map(|r| format!("  resets {}", when(r))).unwrap_or_default()
    )
}

/// "provider · account  ● active  ⏸ limited until 14:00 (reason)"
pub fn group_title(g: &Group) -> String {
    let mut s = format!("{} · {}", g.provider, g.account);
    if g.active {
        s.push_str("  ● active");
    }
    match g.status.as_str() {
        "cooldown" => s.push_str(&format!(
            "  ⏸ limited until {}{}",
            g.cooldown_until.map(when).unwrap_or_default(),
            g.reason.as_ref().map(|r| format!(" ({r})")).unwrap_or_default()
        )),
        "near" => s.push_str("  ⚠ near limit"),
        _ => {}
    }
    s
}

/// Plain-text dashboard (for codex / agy slash commands and pipes).
pub fn render_plain(s: &Stats) -> String {
    let mut o = String::new();
    o.push_str(&format!(
        "llmx usage · last {} · {} req · in {} · out {} · cache r/w {}/{}\n",
        s.window, s.totals.requests, human(s.totals.input), human(s.totals.output), human(s.totals.cache_read), human(s.totals.cache_write)
    ));
    if s.groups.is_empty() {
        o.push_str("\nNo accounts or usage yet. Add one: llmx login claude --profile <name>\n");
    }
    for g in &s.groups {
        o.push('\n');
        o.push_str(&group_title(g));
        o.push('\n');
        for m in &g.meters {
            o.push_str(&meter_line(m));
            o.push('\n');
        }
        if g.rows.is_empty() {
            o.push_str("    (no requests in this window)\n");
        }
        for r in &g.rows {
            o.push_str(&format!(
                "    {:<34} {:>5} req  in {:>8}  out {:>8}  cache {:>8}/{:<8} {:>4} ago{}\n",
                truncate(&r.model, 34),
                r.requests,
                human(r.input),
                human(r.output),
                human(r.cache_read),
                human(r.cache_write),
                ago(r.last_used),
                if r.errors > 0 { format!("  {} err", r.errors) } else { String::new() }
            ));
        }
    }
    o
}
