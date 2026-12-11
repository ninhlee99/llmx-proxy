//! Secrets in the macOS Keychain (service "llmx"), via the `security` tool.
//! Falls back to an error elsewhere: use raw or `env:` keys there.

use anyhow::{bail, Context, Result};
use std::process::Command;

const SERVICE: &str = "llmx";

pub fn set(account: &str, secret: &str) -> Result<()> {
    if !cfg!(target_os = "macos") {
        bail!("keychain storage needs macOS; pass the key as raw text or env:VAR");
    }
    let st = Command::new("security")
        .args(["add-generic-password", "-U", "-s", SERVICE, "-a", account, "-w", secret])
        .status()
        .context("run security")?;
    if !st.success() {
        bail!("security add-generic-password failed");
    }
    Ok(())
}

pub fn get(account: &str) -> Result<String> {
    let out = Command::new("security")
        .args(["find-generic-password", "-s", SERVICE, "-a", account, "-w"])
        .output()
        .context("run security")?;
    if !out.status.success() {
        bail!("no keychain entry llmx/{account}");
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub fn delete(account: &str) {
    let _ = Command::new("security")
        .args(["delete-generic-password", "-s", SERVICE, "-a", account])
        .output();
}
