//! Prompts on the terminal (/dev/tty), so they work while stdin is piped.

use std::io::{BufRead, Write};
use std::process::{Command, Stdio};

use anyhow::{Context, Result};

fn read_tty(prompt: &str, hidden: bool) -> Result<String> {
    eprint!("{prompt}");
    std::io::stderr().flush()?;
    let tty = std::fs::File::open("/dev/tty").context("no terminal to ask on; pass the value as an argument")?;
    let stty = |arg: &str| {
        let _ = Command::new("stty").arg(arg).stdin(Stdio::from(std::fs::File::open("/dev/tty").ok()?)).status();
        Some(())
    };
    if hidden {
        stty("-echo");
    }
    let mut line = String::new();
    let res = std::io::BufReader::new(tty).read_line(&mut line);
    if hidden {
        stty("echo");
        eprintln!();
    }
    res?;
    Ok(line.trim().to_string())
}

/// Not echoed (API keys, tokens).
pub fn read_secret(prompt: &str) -> Result<String> {
    read_tty(prompt, true)
}

/// Echoed (names).
pub fn read_line(prompt: &str) -> Result<String> {
    read_tty(prompt, false)
}
