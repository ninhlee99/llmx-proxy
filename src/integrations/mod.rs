//! Hooks and commands llmx adds to the agents.
//!
//!   prompt_hook.rs   UserPromptSubmit hook entry (task tier)
//!   claude_hook.rs   add / remove that hook in settings.json
//!   claude_env.rs    ANTHROPIC_BASE_URL in settings.json
//!   claude_plugin.rs Claude Code plugin: /llmx (stats, sw, login, api, ...)
//!   slash.rs         llmx command for codex and agy

pub mod claude_env;
pub mod claude_hook;
pub mod claude_plugin;
pub mod prompt_hook;
pub mod slash;
