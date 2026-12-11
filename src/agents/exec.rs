//! Runs one agent CLI, streaming its output, and tells whether it stopped
//! on a usage limit.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use anyhow::Result;

const LIMIT_MARKERS: &[&str] = &[
    "usage limit", "rate limit", "rate_limit", "quota", "429", "limit reached", "too many requests",
    "resource_exhausted", "out of credits", "insufficient credits",
];

const TAIL: usize = 8000;

pub struct Outcome {
    pub code: i32,
    pub limited: bool,
}

/// Keeps the last TAIL bytes, lowercased, for limit detection.
fn pump(r: Box<dyn std::io::Read + Send>, to_err: bool, tail: Arc<Mutex<String>>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        for line in BufReader::new(r).lines().map_while(Result::ok) {
            if to_err {
                eprintln!("{line}");
            } else {
                println!("{line}");
                let _ = std::io::stdout().flush();
            }
            let mut t = tail.lock().unwrap();
            t.push_str(&line.to_lowercase());
            t.push('\n');
            if t.len() > TAIL {
                let cut = (t.len() - TAIL..t.len()).find(|i| t.is_char_boundary(*i)).unwrap_or(t.len());
                t.drain(..cut);
            }
        }
    })
}

pub fn run(argv: &[String], env: &[(String, String)]) -> Result<Outcome> {
    let mut child = Command::new(&argv[0])
        .args(&argv[1..])
        .envs(env.iter().cloned())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let tail = Arc::new(Mutex::new(String::new()));
    let h1 = pump(Box::new(child.stdout.take().unwrap()), false, tail.clone());
    let h2 = pump(Box::new(child.stderr.take().unwrap()), true, tail.clone());
    let status = child.wait()?;
    let _ = (h1.join(), h2.join());
    let code = status.code().unwrap_or(1);
    let t = tail.lock().unwrap();
    Ok(Outcome { code, limited: code != 0 && LIMIT_MARKERS.iter().any(|m| t.contains(m)) })
}

pub fn on_path(bin: &str) -> bool {
    std::env::var_os("PATH").map(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file())).unwrap_or(false)
}
