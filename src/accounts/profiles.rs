//! Login profiles of agent CLIs other than Claude (codex, gemini, agy,
//! opencode, cursor).
//!
//! File-based tools: a profile is a private copy of the tool's own login
//! files. `use` saves the current files back to the active profile, then
//! puts the chosen profile's files in place. The tool keeps refreshing its
//! own login as usual.
//! API-key tools (cursor): a profile is a key in the Keychain, handed to the
//! tool through its environment variable when llmx launches it.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use super::tools::{self, Auth, Tool};
use crate::store::{keys, Store};
use crate::util::tty;
use crate::{paths, secrets};

pub fn dir(tool: &str, profile: &str) -> PathBuf {
    paths::profiles_dir().join(tool).join(profile)
}

pub fn names(tool: &str) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(paths::profiles_dir().join(tool))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    v.sort();
    v
}

pub fn active(store: &Store, tool: &str) -> Option<String> {
    store.kv_get(&keys::profile(tool)).ok().flatten().map(|x| x.0).filter(|p| dir(tool, p).exists())
}

fn secret_name(tool: &str, profile: &str) -> String {
    format!("tool:{tool}:{profile}")
}

fn copy_private(from: &Path, to: &Path) -> Result<()> {
    if let Some(d) = to.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::copy(from, to).with_context(|| format!("copy {} -> {}", from.display(), to.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

/// Real login files -> profile store.
fn stash(files: &[&str], tool: &str, profile: &str) -> Result<usize> {
    let mut n = 0;
    for f in files {
        let real = paths::home().join(f);
        if real.exists() {
            copy_private(&real, &dir(tool, profile).join(f))?;
            n += 1;
        }
    }
    Ok(n)
}

/// Profile store -> real login files (files the profile lacks are removed).
fn restore(files: &[&str], tool: &str, profile: &str) -> Result<()> {
    for f in files {
        let saved = dir(tool, profile).join(f);
        let real = paths::home().join(f);
        if saved.exists() {
            copy_private(&saved, &real)?;
        } else if real.exists() {
            std::fs::remove_file(&real)?;
        }
    }
    Ok(())
}

fn run_login(t: &Tool) -> Result<()> {
    if t.login.is_empty() {
        eprintln!("→ Starting `{}`. Sign in with the account for this profile, then exit it (/quit or Ctrl+C).", t.bin);
    } else {
        eprintln!("→ Running `{} {}`.", t.bin, t.login.join(" "));
    }
    let st = Command::new(t.bin).args(t.login).status().with_context(|| format!("run {}", t.bin))?;
    if !st.success() && !t.login.is_empty() {
        bail!("{} login did not finish", t.name);
    }
    Ok(())
}

fn has_login(files: &[&str]) -> bool {
    files.iter().any(|f| paths::home().join(f).exists())
}

fn check_name(profile: &str) -> Result<()> {
    if profile.is_empty() || profile.starts_with('.') || profile.contains(['/', '\\']) {
        bail!("invalid profile name {profile:?}");
    }
    Ok(())
}

/// `llmx login <tool> --profile <name> --snapshot`: save the login in place
/// now as `profile` (no sign-in) and make it active.
pub fn snapshot(tool: &str, profile: &str) -> Result<()> {
    let t = tools::get(tool)?;
    let Auth::Files(files) = &t.auth else {
        bail!("{tool} keeps no login files to snapshot; use `llmx login {tool} --profile {profile}`");
    };
    check_name(profile)?;
    save_current(&Store::open_default()?, tool, files, profile)?;
    println!("✓ current {tool} login saved as profile {profile} (active)");
    Ok(())
}

/// Copy the login in place to `profile` (replacing its copy, if any) and
/// mark it active.
fn save_current(store: &Store, tool: &str, files: &[&str], profile: &str) -> Result<()> {
    if !has_login(files) {
        bail!("no {tool} login in place to save (none of {} exists)", files.join(", "));
    }
    // Files the login no longer has must not linger in the copy.
    let _ = std::fs::remove_dir_all(dir(tool, profile));
    stash(files, tool, profile)?;
    store.kv_set(&keys::profile(tool), profile)?;
    Ok(())
}

/// Name for the login in place before a new sign-in replaces it.
fn name_current(store: &Store, tool: &str, files: &[&str], current_as: Option<&str>) -> Result<Option<String>> {
    if let Some(n) = current_as {
        return Ok(Some(n.to_string()));
    }
    if let Some(cur) = active(store, tool) {
        return Ok(Some(cur));
    }
    if !has_login(files) {
        return Ok(None);
    }
    let asked = tty::read_line(&format!("Name for your current {tool} login, kept as a profile [default]: ")).unwrap_or_default();
    Ok(Some(if asked.is_empty() { "default".into() } else { asked }))
}

/// Sign a profile in with the tool's official login; an existing profile is
/// signed in again (its old login is replaced once the new one lands).
/// `current_as` names the login in place first (it is kept as that profile).
pub fn login(tool: &str, profile: &str, api_key: Option<String>, current_as: Option<&str>) -> Result<()> {
    let t = tools::get(tool)?;
    check_name(profile)?;
    let store = Store::open_default()?;
    let existed = dir(tool, profile).exists();
    if existed {
        eprintln!("→ {tool} profile {profile} exists: signing it in again.");
    }
    match &t.auth {
        Auth::ClaudeToken => unreachable!("claude is handled by accounts::claude"),
        Auth::ApiKeyEnv(var) => {
            if current_as.is_some() {
                bail!("--current-as is for tools with login files; {tool} profiles are API keys");
            }
            let key = match api_key {
                Some(k) if k != "-" => k,
                _ => tty::read_secret(&format!("{} API key for profile {profile} (hidden; it is passed as {var}): ", t.name))?,
            };
            if key.is_empty() {
                bail!("empty key");
            }
            std::fs::create_dir_all(dir(tool, profile))?;
            if cfg!(target_os = "macos") {
                secrets::set(&secret_name(tool, profile), &key)?;
            } else {
                let p = dir(tool, profile).join("api_key");
                std::fs::write(&p, &key)?;
                copy_private(&p, &p)?;
            }
        }
        Auth::Files(files) => {
            // Keep the login in place now under its profile.
            // When it is the profile being signed in again, this copy is the
            // fallback if the new sign-in fails.
            let current = name_current(&store, tool, files, current_as)?;
            if let Some(cur) = &current {
                check_name(cur)?;
                if has_login(files) {
                    let was = active(&store, tool);
                    save_current(&store, tool, files, cur)?;
                    if was.as_deref() != Some(cur.as_str()) && cur != profile {
                        eprintln!("  (your existing {tool} login is kept as profile \"{cur}\")");
                    }
                } else if current_as.is_some() {
                    bail!("no {tool} login in place to name; drop --current-as");
                }
            }
            // Log out locally so the tool asks to sign in.
            for f in *files {
                let _ = std::fs::remove_file(paths::home().join(f));
            }
            let res = run_login(t);
            if res.is_ok() && has_login(files) {
                let _ = std::fs::remove_dir_all(dir(tool, profile));
                stash(files, tool, profile)?;
            } else {
                if !existed && current.as_deref() != Some(profile) {
                    let _ = std::fs::remove_dir_all(dir(tool, profile));
                }
                if let Some(cur) = current.filter(|c| dir(tool, c).exists()) {
                    restore(files, tool, &cur)?;
                }
                res?;
                bail!("no {tool} login was saved (the files did not appear); your previous login is back in place");
            }
        }
    }
    store.kv_set(&keys::profile(tool), profile)?;
    println!("✓ {tool} profile {profile} {} and active", if existed { "signed in again" } else { "signed in" });
    Ok(())
}

pub fn use_profile(tool: &str, profile: &str) -> Result<()> {
    let t = tools::get(tool)?;
    if !dir(tool, profile).exists() {
        bail!("no {tool} profile {profile} (see `llmx profiles`)");
    }
    let store = Store::open_default()?;
    if let Auth::Files(files) = &t.auth {
        if let Some(cur) = active(&store, tool) {
            if cur == profile {
                println!("{tool} profile {profile} is already active");
                return Ok(());
            }
            stash(files, tool, &cur)?; // the tool may have refreshed its token
        }
        restore(files, tool, profile)?;
    }
    store.kv_set(&keys::profile(tool), profile)?;
    println!("✓ {tool} now uses profile {profile}");
    Ok(())
}

pub fn remove(tool: &str, profile: &str) -> Result<()> {
    tools::get(tool)?;
    let d = dir(tool, profile);
    if !d.exists() {
        bail!("no {tool} profile {profile}");
    }
    secrets::delete(&secret_name(tool, profile));
    std::fs::remove_dir_all(d)?;
    println!("✓ removed {tool} profile {profile}");
    Ok(())
}

/// Environment for launching the tool with a profile (API-key tools).
pub fn env(tool: &str, profile: &str) -> Vec<(String, String)> {
    let Ok(t) = tools::get(tool) else { return vec![] };
    let Auth::ApiKeyEnv(var) = t.auth else { return vec![] };
    let key = secrets::get(&secret_name(tool, profile))
        .or_else(|_| std::fs::read_to_string(dir(tool, profile).join("api_key")).map(|s| s.trim().to_string()).map_err(anyhow::Error::from));
    key.map(|k| vec![(var.to_string(), k)]).unwrap_or_default()
}

pub fn list() -> Result<()> {
    let store = Store::open_default()?;
    for t in tools::TOOLS.iter().filter(|t| !matches!(t.auth, Auth::ClaudeToken)) {
        let all = names(t.name);
        if all.is_empty() {
            continue;
        }
        let cur = active(&store, t.name);
        for p in all {
            let cd = store.cooldown(keys::AGENT_PROVIDER, &format!("{}:{p}", t.name)).ok().flatten();
            println!(
                "{:<9} {:<16}{}{}",
                t.name,
                p,
                if cur.as_deref() == Some(&p) { "  ● active" } else { "" },
                cd.map(|c| format!("  ⏸ limited until {}", crate::util::fmt::when(c.until))).unwrap_or_default()
            );
        }
    }
    Ok(())
}
