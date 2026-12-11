//! The Claude Code plugin (/llmx), embedded in the binary
//! and installed from a local marketplace folder.

use std::path::PathBuf;
use std::process::Command;

use anyhow::Result;

use crate::paths;


macro_rules! file {
    ($rel:literal) => {
        ($rel, include_str!(concat!("../../integrations/claude-code/", $rel)))
    };
}

const FILES: &[(&str, &str)] = &[
    file!(".claude-plugin/marketplace.json"),
    file!("llmx/.claude-plugin/plugin.json"),
    file!("llmx/hooks/hooks.json"),
    file!("llmx/hooks/register.tsx"),
    file!("llmx/hooks/lib/cli.ts"),
    file!("llmx/hooks/lib/format.ts"),
    file!("llmx/hooks/lib/state.ts"),
    file!("llmx/hooks/commands/llmx.ts"),
    file!("llmx/hooks/commands/args.ts"),
    file!("llmx/hooks/panes/stats.tsx"),
    file!("llmx/hooks/panes/accounts.tsx"),
    file!("llmx/types/index.d.ts"),
];

pub fn marketplace_dir() -> PathBuf {
    paths::root().join("claude-plugin")
}

fn write_files() -> Result<PathBuf> {
    let root = marketplace_dir();
    // llmx's own folder: start clean so files dropped from the plugin go too.
    let _ = std::fs::remove_dir_all(&root);
    for (rel, body) in FILES {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap())?;
        std::fs::write(&p, body)?;
    }
    Ok(root)
}

fn ok(o: &std::io::Result<std::process::Output>, also: &str) -> bool {
    o.as_ref()
        .map(|o| o.status.success() || String::from_utf8_lossy(&o.stderr).contains(also) || String::from_utf8_lossy(&o.stdout).contains(also))
        .unwrap_or(false)
}

pub fn install() -> Result<()> {
    let root = write_files()?;
    let add = Command::new("claude").args(["plugin", "marketplace", "add"]).arg(&root).output();
    let inst = Command::new("claude").args(["plugin", "install", "llmx@llmx"]).output();
    if ok(&add, "already") && ok(&inst, "already") {
        println!("✓ Claude Code plugin installed: /llmx stats, /llmx sw, /llmx login, /llmx api … (run /reload-plugins in open sessions)");
    } else {
        println!("⚠ could not install the Claude Code plugin automatically.");
        println!("  In Claude Code run:  /plugin marketplace add {}   then   /plugin install llmx@llmx", root.display());
    }
    Ok(())
}

/// After an update: write the new plugin files and have Claude Code pick them up.
pub fn refresh() {
    if write_files().is_err() {
        return;
    }
    let _ = Command::new("claude").args(["plugin", "marketplace", "update", "llmx"]).output();
    let up = Command::new("claude").args(["plugin", "update", "llmx@llmx"]).output();
    if ok(&up, "already") {
        println!("✓ Claude Code plugin updated (run /reload-plugins in open sessions)");
    }
}

pub fn uninstall() {
    let _ = Command::new("claude").args(["plugin", "uninstall", "llmx@llmx"]).output();
    println!("✓ Claude Code plugin removed");
}
