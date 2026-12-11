//! What each agent CLI needs for a login profile.

pub enum Auth {
    /// Claude subscription pool: token from `claude setup-token`.
    ClaudeToken,
    /// The tool keeps its login in these files (relative to $HOME); a
    /// profile is its own copy of them, swapped into place on `use`.
    Files(&'static [&'static str]),
    /// The tool takes an API key from this environment variable.
    ApiKeyEnv(&'static str),
}

pub struct Tool {
    pub name: &'static str,
    pub bin: &'static str,
    /// Arguments of the official login command. Empty: the tool logs in on
    /// its first interactive start (sign in, then exit it).
    pub login: &'static [&'static str],
    pub auth: Auth,
}

pub const TOOLS: &[Tool] = &[
    Tool { name: "claude", bin: "claude", login: &["setup-token"], auth: Auth::ClaudeToken },
    Tool { name: "codex", bin: "codex", login: &["login"], auth: Auth::Files(&[".codex/auth.json"]) },
    Tool {
        name: "gemini",
        bin: "gemini",
        login: &[],
        auth: Auth::Files(&[".gemini/oauth_creds.json", ".gemini/google_accounts.json"]),
    },
    Tool { name: "agy", bin: "agy", login: &[], auth: Auth::Files(&[".gemini/antigravity-cli/credentials.json"]) },
    Tool { name: "opencode", bin: "opencode", login: &["auth", "login"], auth: Auth::Files(&[".local/share/opencode/auth.json"]) },
    Tool { name: "cursor", bin: "cursor-agent", login: &[], auth: Auth::ApiKeyEnv("CURSOR_API_KEY") },
];

pub fn get(name: &str) -> anyhow::Result<&'static Tool> {
    TOOLS.iter().find(|t| t.name == name).ok_or_else(|| {
        anyhow::anyhow!("unknown tool {name}; one of: {}", TOOLS.iter().map(|t| t.name).collect::<Vec<_>>().join(", "))
    })
}
