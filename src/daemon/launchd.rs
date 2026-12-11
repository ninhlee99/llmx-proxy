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
    // A daemon started by hand would hold the port.
    if let Some(p) = pid::read_pid().filter(|p| pid::alive(*p)) {
        pid::terminate(p);
    }
    std::fs::create_dir_all(plist_path().parent().unwrap())?;
    std::fs::write(plist_path(), plist)?;
    let _ = Command::new("launchctl").args(["bootout", &format!("gui/{}/{LABEL}", uid())]).output();
    let out = Command::new("launchctl").args(["bootstrap", &format!("gui/{}", uid()), &plist_path().to_string_lossy()]).output()?;
    if !out.status.success() {
        bail!("launchctl bootstrap failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    println!("✓ installed launchd agent {LABEL}: llmx now runs at login and restarts if it stops");
    Ok(())
}

pub fn uninstall() -> Result<()> {
    let _ = Command::new("launchctl").args(["bootout", &format!("gui/{}/{LABEL}", uid())]).output();
    if plist_path().exists() {
        std::fs::remove_file(plist_path())?;
    }
    println!("✓ launchd agent removed");
    Ok(())
}

/// Stop the launchd job if it is loaded (used by `daemon stop`).
pub fn bootout() {
    if plist_path().exists() {
        let _ = Command::new("launchctl").args(["bootout", &format!("gui/{}/{LABEL}", uid())]).output();
    }
}
