//! Background proxy: `llmx serve --daemon` and `llmx serve stop|status|restart|install|uninstall|logs`.

mod health;
mod launchd;
mod pid;

use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{bail, Context, Result};

use crate::config::Config;
use crate::paths;

pub use health::{base_url, healthy};
pub use launchd::{install, uninstall};

pub fn start(quiet: bool) -> Result<()> {
    let cfg = Config::load()?;
    if healthy(&cfg) {
        if !quiet {
            println!("✓ llmx already running at {}", base_url(&cfg));
        }
        return Ok(());
    }
    paths::ensure_root()?;
    let log = std::fs::OpenOptions::new().create(true).append(true).open(paths::log_file())?;
    let exe = std::env::current_exe()?;
    let mut cmd = Command::new(exe);
    cmd.arg("serve").stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log);
    #[cfg(unix)]
    unsafe {
        use std::os::unix::process::CommandExt;
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let child = cmd.spawn().context("spawn llmx serve")?;
    pid::write(child.id())?;
    for _ in 0..40 {
        if healthy(&cfg) {
            if !quiet {
                println!("✓ llmx started (pid {}) at {}", child.id(), base_url(&cfg));
            }
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    bail!("llmx did not come up; see {}", paths::log_file().display())
}

pub fn stop() -> Result<()> {
    launchd::bootout();
    match pid::read_pid() {
        Some(p) if pid::alive(p) => {
            pid::terminate(p);
            println!("✓ stopped (pid {p})");
        }
        _ => println!("llmx is not running"),
    }
    Ok(())
}

pub fn status() -> Result<()> {
    let cfg = Config::load()?;
    let up = healthy(&cfg);
    println!("proxy   : {} {}", if up { "● running" } else { "○ stopped" }, base_url(&cfg));
    if let Some(p) = pid::read_pid().filter(|p| pid::alive(*p)) {
        println!("pid     : {p}");
    }
    println!("launchd : {}", if launchd::plist_path().exists() { "installed (starts at login, restarts on crash)" } else { "not installed" });
    println!("config  : {}", paths::config_file().display());
    println!("log     : {}", paths::log_file().display());
    Ok(())
}

/// After an update: put the new binary behind a proxy that is running.
pub fn restart_if_running() -> Result<()> {
    if launchd::kickstart() {
        println!("✓ proxy restarted on the new version");
        return Ok(());
    }
    if pid::read_pid().is_some_and(pid::alive) {
        stop()?;
        start(false)?;
    }
    Ok(())
}

/// Used by wrappers: start the daemon if needed, never fail loudly.
pub fn ensure() -> bool {
    let Ok(cfg) = Config::load() else { return false };
    healthy(&cfg) || start(true).is_ok()
}

pub fn logs(lines: usize) -> Result<()> {
    let text = std::fs::read_to_string(paths::log_file()).unwrap_or_default();
    let all: Vec<&str> = text.lines().collect();
    for l in &all[all.len().saturating_sub(lines)..] {
        println!("{l}");
    }
    Ok(())
}
