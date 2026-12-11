//! `llmx dash`: full-screen view, Esc or q closes it (like /usage).

use std::time::{Duration, Instant};

use anyhow::Result;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};

use crate::config::Config;
use crate::stats::{self, Stats};
use crate::util::fmt;
use crate::store::Store;

const WINDOWS: [&str; 5] = ["5h", "1d", "7d", "30d", "all"];

pub fn run(store: &Store, start_window: &str) -> Result<()> {
    let mut wi = WINDOWS.iter().position(|w| *w == start_window).unwrap_or(0);
    let mut scroll: u16 = 0;
    let mut terminal = ratatui::init();
    let mut last = Instant::now() - Duration::from_secs(60);
    let mut data: Option<Stats> = None;
    let res = (|| -> Result<()> {
        loop {
            if last.elapsed() >= Duration::from_secs(2) {
                let cfg = Config::load().unwrap_or_default();
                data = stats::build(&cfg, store, WINDOWS[wi]).ok();
                last = Instant::now();
            }
            terminal.draw(|f| {
                let area = f.area();
                let [head, body, foot] = Layout::vertical([Constraint::Length(3), Constraint::Min(1), Constraint::Length(1)]).areas(area);
                let tabs: Vec<Span> = WINDOWS
                    .iter()
                    .enumerate()
                    .flat_map(|(i, w)| {
                        let st = if i == wi { Style::new().fg(Color::Black).bg(Color::Cyan).bold() } else { Style::new().fg(Color::Gray) };
                        [Span::styled(format!(" {} {w} ", i + 1), st), Span::raw(" ")]
                    })
                    .collect();
                let summary = data.as_ref().map(|s| {
                    format!(
                        "{} req · in {} · out {} · cache {}/{}",
                        s.totals.requests,
                        fmt::human(s.totals.input),
                        fmt::human(s.totals.output),
                        fmt::human(s.totals.cache_read),
                        fmt::human(s.totals.cache_write)
                    )
                });
                let header = Paragraph::new(vec![Line::from(tabs), Line::from(summary.unwrap_or_default()).fg(Color::Gray)])
                    .block(Block::new().borders(Borders::BOTTOM).title(" llmx · usage ".bold()));
                f.render_widget(header, head);
                f.render_widget(Paragraph::new(lines(data.as_ref(), body.width)).scroll((scroll, 0)), body);
                f.render_widget(Paragraph::new(" Esc/q close · 1-5 window · ↑↓ scroll · r refresh".fg(Color::DarkGray)), foot);
            })?;
            if event::poll(Duration::from_millis(500))? {
                if let Event::Key(k) = event::read()? {
                    if k.kind != KeyEventKind::Press {
                        continue;
                    }
                    match k.code {
                        KeyCode::Esc | KeyCode::Char('q') => return Ok(()),
                        KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => return Ok(()),
                        KeyCode::Char(c @ '1'..='5') => {
                            wi = c as usize - '1' as usize;
                            scroll = 0;
                            last -= Duration::from_secs(60);
                        }
                        KeyCode::Tab => {
                            wi = (wi + 1) % WINDOWS.len();
                            last -= Duration::from_secs(60);
                        }
                        KeyCode::Char('r') => last -= Duration::from_secs(60),
                        KeyCode::Down | KeyCode::Char('j') => scroll = scroll.saturating_add(1),
                        KeyCode::Up | KeyCode::Char('k') => scroll = scroll.saturating_sub(1),
                        KeyCode::PageDown => scroll = scroll.saturating_add(10),
                        KeyCode::PageUp => scroll = scroll.saturating_sub(10),
                        _ => {}
                    }
                }
            }
        }
    })();
    ratatui::restore();
    res
}

fn lines(s: Option<&Stats>, width: u16) -> Vec<Line<'static>> {
    let Some(s) = s else { return vec![Line::from("loading…")] };
    let mut out = vec![];
    if s.groups.is_empty() {
        out.push(Line::from("No accounts or usage yet. Add one: llmx login claude --profile <name>").fg(Color::Gray));
    }
    let model_w = (width as usize).saturating_sub(62).clamp(16, 40);
    for g in &s.groups {
        let color = match g.status.as_str() {
            "cooldown" => Color::Red,
            "near" => Color::Yellow,
            _ => Color::Green,
        };
        out.push(Line::from(vec![
            Span::styled("● ", Style::new().fg(color)),
            Span::styled(format!("{} · {}", g.provider, g.account), Style::new().add_modifier(Modifier::BOLD)),
            Span::styled(if g.active { "  active" } else { "" }, Style::new().fg(Color::Cyan)),
            Span::styled(
                match g.status.as_str() {
                    "cooldown" => format!(
                        "  limited until {}{}",
                        g.cooldown_until.map(fmt::when).unwrap_or_default(),
                        g.reason.as_ref().map(|r| format!(" · {r}")).unwrap_or_default()
                    ),
                    "near" => "  near limit".into(),
                    _ => String::new(),
                },
                Style::new().fg(color),
            ),
        ]));
        for m in &g.meters {
            let c = if m.used >= 0.9 { Color::Red } else if m.used >= 0.75 { Color::Yellow } else { Color::Green };
            out.push(Line::from(vec![
                Span::raw(format!("    {:<10} ", m.name)),
                Span::styled(fmt::bar(m.used, 24), Style::new().fg(c)),
                Span::raw(format!(" {:>3.0}%", m.used * 100.0)),
                Span::styled(m.reset.map(|r| format!("  resets {}", fmt::when(r))).unwrap_or_default(), Style::new().fg(Color::DarkGray)),
            ]));
        }
        if g.rows.is_empty() {
            out.push(Line::from("    no requests in this window").fg(Color::DarkGray));
        } else {
            out.push(
                Line::from(format!(
                    "    {:<model_w$} {:>6} {:>9} {:>9} {:>9} {:>9} {:>6}",
                    "model", "req", "input", "output", "cache r", "cache w", "last"
                ))
                .fg(Color::DarkGray),
            );
        }
        for r in &g.rows {
            out.push(Line::from(vec![
                Span::raw(format!(
                    "    {:<model_w$} {:>6} {:>9} {:>9} {:>9} {:>9} {:>6}",
                    fmt::truncate(&r.model, model_w),
                    r.requests,
                    fmt::human(r.input),
                    fmt::human(r.output),
                    fmt::human(r.cache_read),
                    fmt::human(r.cache_write),
                    fmt::ago(r.last_used)
                )),
                Span::styled(if r.errors > 0 { format!("  {} err", r.errors) } else { String::new() }, Style::new().fg(Color::Red)),
            ]));
        }
        out.push(Line::from(""));
    }
    out
}
