//! Command-line grammar. The same words work in a terminal (`llmx ...`) and
//! inside Claude Code (`/llmx ...`).

use clap::{ArgAction, Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "llmx",
    version,
    disable_version_flag = true,
    about = "Claude account pool with auto-switch, provider fallback and a usage dashboard"
)]
pub struct Cli {
    /// Print version
    #[arg(short = 'v', long = "version", action = ArgAction::Version)]
    version: Option<bool>,
    #[command(subcommand)]
    pub cmd: Cmd,
}


#[derive(Subcommand)]
pub enum Cmd {
    /// Install everything: background proxy, Claude Code hook + env, /llmx command
    Setup {
        /// Don't set ANTHROPIC_BASE_URL in Claude Code settings
        #[arg(long)]
        no_env: bool,
        /// Also run `llmx update` daily (launchd)
        #[arg(long)]
        auto_update: bool,
    },
    /// Undo `setup` (keeps config, accounts and history)
    Unsetup,
    /// Update llmx to the latest release
    Update {
        /// Only check whether a newer release exists
        #[arg(long)]
        check: bool,
        /// Run by the new binary after an update
        #[arg(long, hide = true)]
        finish: bool,
    },
    /// Write a starter config if none exists
    Init,
    /// Run the proxy (foreground; --daemon for background)
    Serve {
        /// Run in the background
        #[arg(long)]
        daemon: bool,
        #[command(subcommand)]
        action: Option<ServeCmd>,
    },

    /// Sign in a profile: `llmx login <tool> <profile>`
    #[command(after_help = LOGIN_HELP)]
    Login {
        /// claude | codex | gemini | agy | opencode | cursor
        tool: String,
        /// Profile name
        #[arg(required_unless_present = "profile_flag")]
        profile: Option<String>,
        #[arg(long = "profile", id = "profile_flag", hide = true, conflicts_with = "profile")]
        profile_flag: Option<String>,
        /// Use this token / API key instead of signing in ("-" prompts, hidden)
        #[arg(long)]
        api_key: Option<String>,
        /// claude: skip `claude setup-token`, just ask for the token
        #[arg(long)]
        no_setup: bool,
        /// Save the current login as this profile, without signing in
        #[arg(long, conflicts_with_all = ["api_key", "no_setup", "current_as"])]
        snapshot: bool,
        /// Name to save the current login under first (default: "default", asked if none is active)
        #[arg(long, value_name = "NAME")]
        current_as: Option<String>,
    },
    /// Remove a profile: `llmx logout <tool> <profile>`
    Logout {
        /// claude | codex | gemini | agy | opencode | cursor
        tool: String,
        /// Profile name
        #[arg(required_unless_present = "profile_flag")]
        profile: Option<String>,
        #[arg(long = "profile", id = "profile_flag", hide = true, conflicts_with = "profile")]
        profile_flag: Option<String>,
    },
    /// Switch profile: `llmx sw <claude-profile>`, `llmx sw next`, `llmx sw <tool> <profile>`
    Sw {
        /// Claude profile, `next`, or a tool name
        first: String,
        /// Profile (when the first argument is a tool)
        second: Option<String>,
    },
    /// List profiles and their status
    Profiles,

    /// Add or manage API keys
    #[command(after_help = API_HELP)]
    Api(ApiArgs),
    /// Expose the proxy to other apps (Anthropic + OpenAI formats)
    #[command(subcommand)]
    Endpoint(EndpointCmd),
    /// List, enable or disable providers
    #[command(subcommand)]
    Provider(ProviderCmd),
    /// Usage limits and switch threshold
    #[command(subcommand)]
    Limit(LimitCmd),
    /// Fallback chains per task tier
    #[command(subcommand)]
    Route(RouteCmd),
    /// Show or clear cooldowns (rate-limited accounts / keys / agents)
    #[command(subcommand)]
    Cooldown(CooldownCmd),

    /// Proxy, accounts and cooldowns at a glance
    Status,
    /// Usage numbers
    Stats {
        /// Time window, e.g. 5h, 24h, 7d
        #[arg(short, long, default_value = "5h")]
        window: String,
        /// Print JSON
        #[arg(long)]
        json: bool,
    },
    /// Full-screen usage dashboard (Esc closes)
    Dash {
        /// Time window, e.g. 5h, 24h, 7d
        #[arg(short, long, default_value = "5h")]
        window: String,
        /// Print once as text instead
        #[arg(long)]
        plain: bool,
    },
    /// Rate a task easy / medium / hard
    Classify { text: Vec<String> },
    /// Claude Code hook entry points
    #[command(subcommand, hide = true)]
    Hook(HookCmd),
    /// Install the /llmx command for codex and agy
    Integrations {
        /// Show what would be written
        #[arg(long)]
        dry_run: bool,
    },
    /// Run a task with the best available agent, falling over on limits
    Run {
        /// Force a tier: easy | medium | hard (default: classified)
        #[arg(long)]
        tier: Option<String>,
        /// Only use this agent
        #[arg(long)]
        agent: Option<String>,
        task: Vec<String>,
    },
    /// Start Claude Code through the proxy
    Claude {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Start another agent CLI with its active profile (required for cursor)
    Launch {
        /// codex | gemini | agy | opencode | cursor
        tool: String,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

const LOGIN_HELP: &str = "Examples:\n  llmx login claude work\n  llmx login codex personal --api-key -\n  llmx login claude work --snapshot";

const API_HELP: &str = "Examples:\n  llmx api openrouter --api-key K\n  llmx api --endpoint URL --provider NAME --api-key K\n  llmx api --list\n  llmx api --rm openrouter/<key-id>";

#[derive(clap::Args)]
pub struct ApiArgs {
    /// Preset: anthropic openai gemini openrouter opencode deepseek groq mistral xai
    pub preset: Option<String>,
    /// The key ("-" prompts, hidden)
    #[arg(long)]
    pub api_key: Option<String>,
    /// Custom base URL (needs --provider)
    #[arg(long)]
    pub endpoint: Option<String>,
    /// Provider name (default: the preset)
    #[arg(long)]
    pub provider: Option<String>,
    /// API format of a custom endpoint: openai (default) | anthropic
    #[arg(long)]
    pub kind: Option<String>,
    /// Label for the key
    #[arg(long)]
    pub label: Option<String>,
    /// Allow the external endpoint to use this provider
    #[arg(long)]
    pub external: bool,
    /// List providers and keys
    #[arg(long)]
    pub list: bool,
    /// Remove `<provider>` or one key `<provider>/<key-id>`
    #[arg(long, value_name = "TARGET")]
    pub rm: Option<String>,
}

#[derive(Subcommand)]
pub enum ServeCmd {
    /// Stop the background proxy
    Stop,
    /// Restart the background proxy
    Restart,
    /// Is the background proxy running?
    Status,
    /// Start at login and restart on crash (launchd)
    Install,
    /// Undo `install`
    Uninstall,
    /// Show the last log lines
    Logs {
        /// Number of lines
        #[arg(short, default_value_t = 50)]
        n: usize,
    },
}

#[derive(Subcommand)]
pub enum EndpointCmd {
    /// Turn it on (creates a "default" token if none exists)
    Enable,
    /// Turn it off
    Disable,
    /// Status, URLs, models and allowed providers
    Info,
    /// Manage bearer tokens for apps
    #[command(subcommand)]
    Token(TokenCmd),
}

#[derive(Subcommand)]
pub enum TokenCmd {
    /// Create a token
    Create { name: String },
    /// List tokens
    List,
    /// Remove a token
    Rm { name: String },
}

#[derive(Subcommand)]
pub enum ProviderCmd {
    /// List providers
    List,
    /// Enable a provider
    Enable { name: String },
    /// Disable a provider
    Disable { name: String },
    /// Allow (on) or forbid (off) the external endpoint to use it
    External {
        name: String,
        /// on | off
        on: String,
    },
}

#[derive(Subcommand)]
pub enum LimitCmd {
    /// Set a limit: `llmx limit set openrouter --window 30d --tokens 50000000`
    Set {
        provider: String,
        /// Window, e.g. 5h, 7d, 30d
        #[arg(long)]
        window: String,
        /// Max tokens in the window
        #[arg(long)]
        tokens: Option<u64>,
        /// Max requests in the window
        #[arg(long)]
        requests: Option<u64>,
        /// Apply to one key only
        #[arg(long)]
        key: Option<String>,
    },
    /// Switch away at this share of a limit (0.05-1.0, default 0.9)
    Threshold { provider: String, value: f64 },
    /// Remove a provider's limits
    Clear { provider: String },
}

#[derive(Subcommand)]
pub enum RouteCmd {
    /// Set a chain: `llmx route set hard anthropic/claude-opus-5-5 openrouter/<model>`
    Set {
        /// easy | medium | hard
        tier: String,
        /// provider/model, in fallback order
        targets: Vec<String>,
    },
    /// Show all chains
    Show,
}

#[derive(Subcommand)]
pub enum CooldownCmd {
    /// List active cooldowns
    List,
    /// Clear all, a provider's, or one account's cooldown
    Clear {
        provider: Option<String>,
        account: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum HookCmd {
    /// UserPromptSubmit entry (reads JSON on stdin)
    Prompt,
    /// Add the hook to Claude Code settings
    Install,
    /// Remove the hook from Claude Code settings
    Uninstall,
}
