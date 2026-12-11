//! The llmx command for codex (custom prompt `/prompts:llmx`) and agy
//! (skill `/llmx`). Neither has an overlay API, so the agent runs the CLI
//! and prints what it says. The full-screen view there is `llmx dash` in a
//! terminal.

use std::path::PathBuf;

use anyhow::Result;

use crate::paths;

const CODEX_PROMPT: &str = r#"---
description: llmx — dash (usage), sw <profile> (switch account), login, api, profiles
argument-hint: dash | sw <profile> | profiles | ...
---

Run this shell command and show its output exactly as printed, inside one fenced code block, with no commentary before or after. If the arguments start with `dash`, add `--plain`.

    llmx $ARGUMENTS
"#;

const AGY_SKILL: &str = r#"---
name: llmx
description: Run the llmx CLI (dash = usage dashboard, sw <profile> = switch account, profiles, login, api). Use when the user types /llmx.
---

Run `llmx <arguments the user gave>` in the terminal (for `dash`, add `--plain`) and show its output exactly as printed, inside one fenced code block, with no commentary.
"#;

fn targets() -> Vec<(PathBuf, &'static str)> {
    let home = paths::home();
    vec![
        (home.join(".codex/prompts/llmx.md"), CODEX_PROMPT),
        (home.join(".gemini/antigravity-cli/skills/llmx/SKILL.md"), AGY_SKILL),
    ]
}

pub fn install(dry_run: bool) -> Result<()> {
    for (p, body) in targets() {
        if dry_run {
            println!("would write {}", p.display());
            continue;
        }
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(&p, body)?;
        println!("✓ wrote {}", p.display());
    }
    Ok(())
}

pub fn uninstall() {
    for (p, _) in targets() {
        let _ = std::fs::remove_file(&p);
        if let Some(d) = p.parent().filter(|d| d.ends_with("llmx")) {
            let _ = std::fs::remove_dir(d);
        }
    }
}
