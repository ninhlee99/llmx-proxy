//! macOS launchd agent: llmx runs at login and restarts if it stops.

use std::path::PathBuf;
use std::process::Command;

use anyhow::{bail, Result};

use super::pid;
use crate::paths;

pub const LABEL: &str = "dev.llmx.proxy";

pub fn uid() -> u32 {
    unsafe { libc::getuid() }
}

pub fn plist_path() -> PathBuf {
    paths::home().join("Library/LaunchAgents").join(format!("{LABEL}.plist"))
}

pub fn install() -> Result<()> {
    if !cfg!(target_os = "macos") {
        bail!("launchd is macOS only; on Linux use a systemd user unit running `llmx serve`");
    }
    let exe = std::env::current_exe()?;
    let log = paths::log_file();
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>
  <key>ProgramArguments</key><array><string>{}</string><string>serve</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>StandardOutPath</key><string>{}</string>
  <key>StandardErrorPath</key><string>{}</string>
</dict>
</plist>
"#,
        exe.display(),
        log.display(),
        log.display()
    );
    std::fs::create_dir_all(plist_path().parent().unwrap())?;
    std::fs::write(plist_path(), plist)?;
    bootout();
    wait_unloaded();
    stop_strays();
    bootstrap_with_retry()?;
    println!("✓ installed launchd agent {LABEL}: llmx now runs at login and restarts if it stops");
    Ok(())
}

pub fn uninstall() -> Result<()> {
    bootout();
    wait_unloaded();
    if plist_path().exists() {
        std::fs::remove_file(plist_path())?;
    }
    println!("✓ launchd agent removed");
    Ok(())
}

fn target() -> String {
    format!("gui/{}/{LABEL}", uid())
}

fn loaded() -> bool {
    Command::new("launchctl").args(["print", &target()]).output().map(|o| o.status.success()).unwrap_or(false)
}

/// Restart the launchd job on the binary now on disk. False if not loaded.
pub fn kickstart() -> bool {
    loaded() && Command::new("launchctl").args(["kickstart", "-k", &target()]).output().map(|o| o.status.success()).unwrap_or(false)
}

/// Stop the launchd job if it is loaded (used by `daemon stop`).
pub fn bootout() {
    if loaded() {
        let _ = Command::new("launchctl").args(["bootout", &target()]).output();
    }
}

/// bootout returns before the job is gone; bootstrapping too soon fails with
/// "Input/output error".
fn wait_unloaded() {
    for _ in 0..50 {
        if !loaded() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// An `llmx serve` started outside launchd (by hand, or an old run) would
/// hold the port and make the launchd one exit.
fn stop_strays() {
    if let Some(p) = pid::read_pid().filter(|p| pid::alive(*p)) {
        pid::terminate(p);
    }
    let Ok(cfg) = crate::config::Config::load() else { return };
    let port = cfg.server.listen.rsplit(':').next().unwrap_or("8787").to_string();
    let Ok(out) = Command::new("lsof").args(["-t", "-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN"]).output() else { return };
    for p in String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.trim().parse::<i32>().ok()) {
        let name = Command::new("ps").args(["-o", "comm=", "-p", &p.to_string()]).output();
        if name.map(|o| String::from_utf8_lossy(&o.stdout).trim().ends_with("llmx")).unwrap_or(false) {
            pid::terminate(p);
        }
    }
}

fn bootstrap_with_retry() -> Result<()> {
    let mut last = String::new();
    for _ in 0..5 {
        let out = Command::new("launchctl").args(["bootstrap", &format!("gui/{}", uid()), &plist_path().to_string_lossy()]).output()?;
        if out.status.success() || loaded() {
            return Ok(());
        }
        last = String::from_utf8_lossy(&out.stderr).trim().to_string();
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    bail!("launchctl bootstrap failed: {last}")
}
