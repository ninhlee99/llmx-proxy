//! `llmx update`: replace this binary with the latest GitHub release, then
//! let the new binary refresh what it ships (proxy, Claude Code plugin).
//! `llmx setup --auto-update`: a launchd job runs `llmx update` once a day.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::{daemon, paths};

const REPO: &str = "ninhlee99/llmx-proxy";
pub const AUTO_LABEL: &str = "dev.llmx.update";
const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// Release asset for this machine, named like the install script's.
fn asset_name() -> Result<String> {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        o => o,
    };
    Ok(format!("llmx-{os}-{}", std::env::consts::ARCH))
}

fn parse_version(v: &str) -> Vec<u64> {
    v.trim_start_matches('v').split(['.', '-']).take(3).map(|p| p.parse().unwrap_or(0)).collect()
}

fn newer(latest: &str, current: &str) -> bool {
    parse_version(latest) > parse_version(current)
}

struct Release {
    tag: String,
    url: Option<String>,
}

fn latest_release(asset: &str) -> Result<Release> {
    #[derive(serde::Deserialize)]
    struct Asset {
        name: String,
        browser_download_url: String,
    }
    #[derive(serde::Deserialize)]
    struct Rel {
        tag_name: String,
        assets: Vec<Asset>,
    }
    let rel: Rel = tokio::runtime::Runtime::new()?.block_on(async {
        reqwest::Client::new()
            .get(format!("https://api.github.com/repos/{REPO}/releases/latest"))
            .header("User-Agent", concat!("llmx/", env!("CARGO_PKG_VERSION")))
            .header("Accept", "application/vnd.github+json")
            .send()
            .await?
            .error_for_status()?
            .json()
            .await
    })
    .context("ask GitHub for the latest release")?;
    let url = rel.assets.into_iter().find(|a| a.name == asset).map(|a| a.browser_download_url);
    Ok(Release { tag: rel.tag_name, url })
}

fn download(url: &str, to: &Path) -> Result<()> {
    let bytes = tokio::runtime::Runtime::new()?
        .block_on(async {
            reqwest::Client::new()
                .get(url)
                .header("User-Agent", concat!("llmx/", env!("CARGO_PKG_VERSION")))
                .send()
                .await?
                .error_for_status()?
                .bytes()
                .await
        })
        .context("download the release")?;
    if bytes.len() < 1024 {
        bail!("the download is too small to be llmx ({} bytes)", bytes.len());
    }
    std::fs::write(to, &bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

fn installed_exe() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let exe = exe.canonicalize().unwrap_or(exe);
    if exe.components().any(|c| c.as_os_str() == "target") {
        bail!("this is a build from source ({}); update it with `git pull && cargo install --path .`", exe.display());
    }
    Ok(exe)
}

/// `llmx update [--check]`.
pub fn run(check: bool) -> Result<()> {
    let asset = asset_name()?;
    let rel = latest_release(&asset)?;
    if !newer(&rel.tag, CURRENT) {
        println!("✓ llmx {CURRENT} is the latest");
        return Ok(());
    }
    if check {
        println!("llmx {} is out (you have {CURRENT}); run `llmx update`", rel.tag.trim_start_matches('v'));
        return Ok(());
    }
    let Some(url) = rel.url else {
        bail!("release {} has no {asset} binary; build from source: cargo install --git https://github.com/{REPO}", rel.tag);
    };
    let exe = installed_exe()?;
    // Same folder, so the rename below is atomic and never leaves a half binary.
    let tmp = exe.with_file_name(format!(".llmx-update-{}", std::process::id()));
    let res = download(&url, &tmp).and_then(|_| {
        let out = Command::new(&tmp).arg("--version").output().context("run the new binary")?;
        if !out.status.success() {
            bail!("the new binary does not run");
        }
        std::fs::rename(&tmp, &exe).with_context(|| format!("replace {}", exe.display()))?;
        Ok(())
    });
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res?;
    println!("✓ llmx updated {CURRENT} → {}", rel.tag.trim_start_matches('v'));
    // The new binary refreshes the parts it ships.
    let out = Command::new(&exe).args(["update", "--finish"]).output()?;
    print!("{}", String::from_utf8_lossy(&out.stdout));
    match out.status.code() {
        Some(0) => Ok(()),
        // A release from before `update --finish` (clap: unknown command):
        // restart the proxy from here; the exe path now holds the new binary.
        Some(2) => {
            daemon::restart_if_running()?;
            println!("  run `llmx setup` once to refresh the Claude Code plugin");
            Ok(())
        }
        _ => {
            eprint!("{}", String::from_utf8_lossy(&out.stderr));
            bail!("updated, but refreshing the proxy / plugin failed; run `llmx setup` again")
        }
    }
}

/// `llmx update --finish`, run by the new binary right after it is in place.
pub fn finish() -> Result<()> {
    daemon::restart_if_running()?;
    if crate::integrations::claude_plugin::marketplace_dir().exists() {
        crate::integrations::claude_plugin::refresh();
    }
    Ok(())
}

fn auto_plist() -> PathBuf {
    paths::home().join("Library/LaunchAgents").join(format!("{AUTO_LABEL}.plist"))
}

fn auto_target() -> String {
    format!("gui/{}/{AUTO_LABEL}", unsafe { libc::getuid() })
}

fn auto_plist_xml(exe: &Path, log: &Path) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{AUTO_LABEL}</string>
  <key>ProgramArguments</key><array><string>{}</string><string>update</string></array>
  <key>StartCalendarInterval</key><dict><key>Hour</key><integer>12</integer><key>Minute</key><integer>0</integer></dict>
  <key>StandardOutPath</key><string>{}</string>
  <key>StandardErrorPath</key><string>{}</string>
</dict>
</plist>
"#,
        exe.display(),
        log.display(),
        log.display()
    )
}

/// Daily `llmx update` through launchd (a run missed while asleep happens on wake).
pub fn install_auto() -> Result<()> {
    if !cfg!(target_os = "macos") {
        println!("⚠ auto-update uses launchd (macOS); elsewhere add `llmx update` to cron, e.g. `0 12 * * * {}`", std::env::current_exe()?.display());
        return Ok(());
    }
    let exe = installed_exe()?;
    let log = paths::root().join("update.log");
    let plist = auto_plist_xml(&exe, &log);
    std::fs::create_dir_all(auto_plist().parent().unwrap())?;
    std::fs::write(auto_plist(), plist)?;
    let _ = Command::new("launchctl").args(["bootout", &auto_target()]).output();
    let out = Command::new("launchctl")
        .args(["bootstrap", &format!("gui/{}", unsafe { libc::getuid() })])
        .arg(auto_plist())
        .output()?;
    if !out.status.success() {
        bail!("launchctl bootstrap {AUTO_LABEL}: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    println!("✓ auto-update on: `llmx update` runs every day at 12:00 (log: {})", log.display());
    Ok(())
}

pub fn uninstall_auto() {
    if !auto_plist().exists() {
        return;
    }
    let _ = Command::new("launchctl").args(["bootout", &auto_target()]).output();
    let _ = std::fs::remove_file(auto_plist());
    println!("✓ auto-update off");
}

#[cfg(test)]
mod tests {
    use super::{auto_plist_xml, newer};
    use std::path::Path;

    #[test]
    fn compares_versions() {
        assert!(newer("v0.1.3", "0.1.2"));
        assert!(newer("v0.2.0", "0.1.10"));
        assert!(newer("0.1.10", "0.1.9"));
        assert!(!newer("v0.1.2", "0.1.2"));
        assert!(!newer("v0.1.1", "0.1.2"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn auto_update_plist_is_valid() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.plist");
        std::fs::write(&p, auto_plist_xml(Path::new("/u/bin/llmx"), Path::new("/u/update.log"))).unwrap();
        let out = std::process::Command::new("plutil").arg("-lint").arg(&p).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        let json = std::process::Command::new("plutil").args(["-convert", "json", "-o", "-"]).arg(&p).output().unwrap();
        let v: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
        assert_eq!(v["ProgramArguments"], serde_json::json!(["/u/bin/llmx", "update"]));
        assert_eq!(v["StartCalendarInterval"]["Hour"], 12);
    }
}
