use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::paths;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Anthropic Messages API (api.anthropic.com or compatible).
    Anthropic,
    /// OpenAI-compatible Chat Completions (OpenRouter, Gemini, OpenCode, DeepSeek...).
    Openai,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Key {
    pub id: String,
    #[serde(default)]
    pub label: String,
    /// Raw key, or `env:VAR` to read it from the environment.
    pub key: String,
}

impl Key {
    /// Raw value, `env:VAR`, or `keychain:<account>` (macOS Keychain, service "llmx").
    pub fn resolve(&self) -> Result<String> {
        if let Some(var) = self.key.strip_prefix("env:") {
            std::env::var(var).with_context(|| format!("env var {var} is not set"))
        } else if let Some(acct) = self.key.strip_prefix("keychain:") {
            crate::secrets::get(acct)
        } else {
            Ok(self.key.clone())
        }
    }
    pub fn display(&self) -> String {
        if !self.label.is_empty() {
            self.label.clone()
        } else {
            self.id.clone()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Limit {
    /// "5h", "1d", "7d", "30d" ...
    pub window: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_requests: Option<u64>,
    /// Apply to one key only (None = every key of the provider).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

pub fn parse_window(w: &str) -> Result<i64> {
    let w = w.trim();
    let (num, unit) = w.split_at(w.len() - 1);
    let n: i64 = num.parse().with_context(|| format!("bad window {w}"))?;
    Ok(match unit {
        "m" => n * 60,
        "h" => n * 3600,
        "d" => n * 86400,
        "w" => n * 7 * 86400,
        _ => bail!("bad window unit in {w} (use m/h/d/w)"),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Provider {
    pub name: String,
    pub kind: Kind,
    pub base_url: String,
    /// A pool of Claude subscription accounts (tokens from `claude setup-token`).
    /// With no keys, the caller's own Claude Code login is forwarded unchanged.
    /// Only requests coming from Claude Code itself are served by it.
    #[serde(default, alias = "passthrough")]
    pub subscription: bool,
    /// May serve requests from the external API endpoint. Never true for a
    /// subscription provider (enforced on load: keeps accounts safe).
    #[serde(default)]
    pub external: bool,
    #[serde(default = "default_threshold")]
    pub threshold: f64,
    #[serde(default)]
    pub keys: Vec<Key>,
    #[serde(default)]
    pub limits: Vec<Limit>,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn default_threshold() -> f64 {
    0.9
}
fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Server {
    #[serde(default = "default_listen")]
    pub listen: String,
    #[serde(default = "default_timeout")]
    pub upstream_timeout_secs: u64,
    /// Log incoming header names (never values) for diagnostics.
    #[serde(default)]
    pub log_headers: bool,
}
fn default_listen() -> String {
    "127.0.0.1:8787".into()
}
fn default_timeout() -> u64 {
    900
}
impl Default for Server {
    fn default() -> Self {
        Self { listen: default_listen(), upstream_timeout_secs: default_timeout(), log_headers: false }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiToken {
    pub name: String,
    pub token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Api {
    /// External endpoint for other apps (Anthropic + OpenAI formats).
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub tokens: Vec<ApiToken>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Routing {
    /// Use the UserPromptSubmit classification to pick fallback tiers.
    #[serde(default = "yes")]
    pub use_classifier: bool,
    /// Fallback chains: "provider/model" in order of preference.
    #[serde(default)]
    pub easy: Vec<String>,
    #[serde(default)]
    pub medium: Vec<String>,
    #[serde(default)]
    pub hard: Vec<String>,
}
impl Default for Routing {
    fn default() -> Self {
        Self { use_classifier: true, easy: vec![], medium: vec![], hard: vec![] }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Agent {
    pub name: String,
    /// argv; `{prompt}` is replaced by the task text.
    pub argv: Vec<String>,
    /// Tiers this agent is suited for.
    #[serde(default)]
    pub tiers: Vec<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Config {
    #[serde(default)]
    pub server: Server,
    #[serde(default)]
    pub api: Api,
    #[serde(default)]
    pub routing: Routing,
    #[serde(default)]
    pub providers: Vec<Provider>,
    #[serde(default)]
    pub agents: Vec<Agent>,
}

impl Config {
    pub fn starter() -> Self {
        Config {
            providers: vec![Provider {
                name: "claude".into(),
                kind: Kind::Anthropic,
                base_url: "https://api.anthropic.com".into(),
                subscription: true,
                external: false,
                threshold: 0.9,
                keys: vec![],
                limits: vec![],
                enabled: true,
            }],
            agents: vec![
                Agent { name: "claude".into(), argv: s(&["claude", "-p", "{prompt}"]), tiers: s(&["medium", "hard"]), enabled: true },
                Agent { name: "codex".into(), argv: s(&["codex", "exec", "{prompt}"]), tiers: s(&["medium", "hard"]), enabled: true },
                Agent { name: "gemini".into(), argv: s(&["gemini", "-p", "{prompt}"]), tiers: s(&["easy", "medium"]), enabled: true },
                Agent { name: "agy".into(), argv: s(&["agy", "-p", "{prompt}"]), tiers: s(&["easy", "medium"]), enabled: false },
                Agent { name: "opencode".into(), argv: s(&["opencode", "run", "{prompt}"]), tiers: s(&["easy"]), enabled: false },
                Agent { name: "cursor".into(), argv: s(&["cursor-agent", "-p", "{prompt}"]), tiers: s(&["medium"]), enabled: false },
            ],
            ..Default::default()
        }
    }

    pub fn load() -> Result<Self> {
        let p = paths::config_file();
        if !p.exists() {
            return Ok(Self::starter());
        }
        let text = std::fs::read_to_string(&p)?;
        let mut cfg: Config = toml::from_str(&text).with_context(|| format!("parse {}", p.display()))?;
        cfg.sanitize();
        Ok(cfg)
    }

    /// Hard safety rules, applied whatever the file says.
    pub fn sanitize(&mut self) {
        for p in &mut self.providers {
            if p.subscription {
                p.external = false;
            }
            p.threshold = p.threshold.clamp(0.05, 1.0);
        }
    }

    pub fn save(&self) -> Result<()> {
        paths::ensure_root()?;
        let text = toml::to_string_pretty(self)?;
        let p = paths::config_file();
        let tmp = p.with_extension("toml.tmp");
        {
            use std::io::Write;
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let mut f = opts.open(&tmp)?;
            f.write_all(text.as_bytes())?;
        }
        std::fs::rename(tmp, p)?;
        Ok(())
    }

    pub fn provider(&self, name: &str) -> Option<&Provider> {
        self.providers.iter().find(|p| p.name == name)
    }
    pub fn provider_mut(&mut self, name: &str) -> Result<&mut Provider> {
        self.providers
            .iter_mut()
            .find(|p| p.name == name)
            .with_context(|| format!("no provider named {name}"))
    }

    pub fn chain(&self, tier: &str) -> &[String] {
        match tier {
            "easy" => &self.routing.easy,
            "hard" => &self.routing.hard,
            _ => &self.routing.medium,
        }
    }

    pub fn is_loopback(&self) -> bool {
        let host = self.server.listen.rsplit_once(':').map(|x| x.0).unwrap_or("");
        matches!(host, "127.0.0.1" | "localhost" | "[::1]" | "::1")
    }
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

/// Known OpenAI-compatible / Anthropic endpoints.
pub fn preset(name: &str) -> Option<(Kind, &'static str)> {
    Some(match name {
        "anthropic" => (Kind::Anthropic, "https://api.anthropic.com"),
        "openrouter" => (Kind::Openai, "https://openrouter.ai/api/v1"),
        "gemini" => (Kind::Openai, "https://generativelanguage.googleapis.com/v1beta/openai"),
        "opencode" => (Kind::Openai, "https://opencode.ai/zen/v1"),
        "deepseek" => (Kind::Openai, "https://api.deepseek.com/v1"),
        "openai" => (Kind::Openai, "https://api.openai.com/v1"),
        "groq" => (Kind::Openai, "https://api.groq.com/openai/v1"),
        "mistral" => (Kind::Openai, "https://api.mistral.ai/v1"),
        "xai" => (Kind::Openai, "https://api.x.ai/v1"),
        _ => return None,
    })
}

/// Split "provider/model" at the first slash (models may contain slashes).
pub fn split_target(t: &str) -> (&str, Option<&str>) {
    match t.split_once('/') {
        Some((p, m)) if !m.is_empty() => (p, Some(m)),
        Some((p, _)) => (p, None),
        None => (t, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows() {
        assert_eq!(parse_window("5h").unwrap(), 18000);
        assert_eq!(parse_window("7d").unwrap(), 604800);
        assert!(parse_window("5x").is_err());
    }
    #[test]
    fn subscription_never_external() {
        let mut c = Config::starter();
        c.providers[0].external = true;
        c.sanitize();
        assert!(!c.providers[0].external);
    }
    #[test]
    fn targets() {
        assert_eq!(split_target("openrouter/anthropic/claude-x"), ("openrouter", Some("anthropic/claude-x")));
        assert_eq!(split_target("gemini"), ("gemini", None));
    }
}
