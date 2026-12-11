//! Command-line grammar. The same words work in a terminal (`llmx ...`) and
//! inside Claude Code (`/llmx ...`).

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "llmx", version, about = "Claude account pool with auto-switch, provider fallback and usage dashboard for AI coding agents")]
pub struct Cli {
    #[command(subcommand)]
    pub cmd: Cmd,
}

#[derive(Subcommand)]
pub enum Cmd {
    /// One-shot setup: background proxy, Claude Code hook + env, /llmx command
    Setup {
        /// Leave ANTHROPIC_BASE_URL out of Claude Code settings
        #[arg(long)]
        no_env: bool,
    },
    /// Undo `setup` (keeps config, accounts and history)
    Unsetup,
    /// Write a starter config if none exists
    Init,
    /// Run the proxy in the foreground; `--daemon` runs it in the background; subcommands manage the background proxy
    Serve {
        /// Start in the background instead of the foreground
        #[arg(long)]
        daemon: bool,
        #[command(subcommand)]
        action: Option<ServeCmd>,
    },

    /// Sign a profile in: claude | codex | gemini | agy | opencode | cursor
    Login {
        tool: String,
        #[arg(long)]
        profile: String,
        /// Token / API key instead of the interactive login ("-" asks, hidden)
        #[arg(long)]
        api_key: Option<String>,
        /// claude: skip `claude setup-token`, only ask for the token
        #[arg(long)]
        no_setup: bool,
    },
    /// Remove a profile
    Logout {
        tool: String,
        #[arg(long)]
        profile: String,
    },
    /// Switch now: `llmx sw <profile>` (Claude account), `llmx sw next`,
    /// or `llmx sw <tool> <profile>` (codex, gemini, agy, opencode, cursor)
    Sw { first: String, second: Option<String> },
    /// Every profile and Claude account, with status
    Profiles,

    /// Add API keys: `llmx api openrouter --api-key K` or
    /// `llmx api --endpoint URL --provider NAME --api-key K`
    Api(ApiArgs),
    /// External endpoint for other apps (Anthropic + OpenAI formats)
    #[command(subcommand)]
    Endpoint(EndpointCmd),
    /// Providers: list, enable, disable, external use
    #[command(subcommand)]
    Provider(ProviderCmd),
    /// Usage limits and switch threshold
    #[command(subcommand)]
    Limit(LimitCmd),
    /// Fallback chains per task tier
    #[command(subcommand)]
    Route(RouteCmd),
    /// Cooldowns (limited accounts / keys / agents)
    #[command(subcommand)]
    Cooldown(CooldownCmd),

    /// Proxy, accounts and cooldowns at a glance
    Status,
    /// Usage numbers
    Stats {
        #[arg(short, long, default_value = "5h")]
        window: String,
        #[arg(long)]
        json: bool,
    },
    /// Full-screen usage dashboard (Esc closes)
    Dash {
        #[arg(short, long, default_value = "5h")]
        window: String,
        /// Print once as text (pipes, other agents)
        #[arg(long)]
        plain: bool,
    },
    /// Rate a task easy / medium / hard
    Classify { text: Vec<String> },
    /// Claude Code hook entry points
    #[command(subcommand)]
    Hook(HookCmd),
    /// Write the llmx command for codex and agy
    Integrations {
        #[arg(long)]
        dry_run: bool,
    },
    /// Hand a task to the best available agent CLI (falls over on limits)
    Run {
        #[arg(long)]
        tier: Option<String>,
        #[arg(long)]
        agent: Option<String>,
        task: Vec<String>,
    },
    /// Start Claude Code through the proxy
    Claude {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Start another agent CLI with its active profile (cursor needs this for its key)
    Launch {
        tool: String,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

#[derive(clap::Args)]
pub struct ApiArgs {
    /// Preset: anthropic openai gemini openrouter opencode deepseek groq mistral xai
    pub preset: Option<String>,
    #[arg(long)]
    pub api_key: Option<String>,
    /// Custom base URL (with --provider)
    #[arg(long)]
    pub endpoint: Option<String>,
    /// Provider name (defaults to the preset)
    #[arg(long)]
    pub provider: Option<String>,
    /// API format of a custom endpoint: openai (default) or anthropic
    #[arg(long)]
    pub kind: Option<String>,
    #[arg(long)]
    pub label: Option<String>,
    /// Let the external endpoint use this provider
    #[arg(long)]
    pub external: bool,
    /// List providers and keys
    #[arg(long)]
    pub list: bool,
    /// Remove `<provider>` or one key `<provider>/<key-id>`
    #[arg(long)]
    pub rm: Option<String>,
}

#[derive(Subcommand)]
pub enum ServeCmd {
    Stop,
    Restart,
    Status,
    /// Run at login and restart on crash (launchd)
    Install,
    Uninstall,
    Logs {
        #[arg(short, default_value_t = 50)]
        n: usize,
    },
}

#[derive(Subcommand)]
pub enum EndpointCmd {
    Enable,
    Disable,
    Info,
    /// Bearer tokens for apps
    #[command(subcommand)]
    Token(TokenCmd),
}

#[derive(Subcommand)]
pub enum TokenCmd {
    Create { name: String },
    List,
    Rm { name: String },
}

#[derive(Subcommand)]
pub enum ProviderCmd {
    List,
    Enable { name: String },
    Disable { name: String },
    /// Allow / forbid the external endpoint to use it: on | off
    External { name: String, on: String },
}

#[derive(Subcommand)]
pub enum LimitCmd {
    /// `llmx limit set openrouter --window 30d --tokens 50000000`
    Set {
        provider: String,
        #[arg(long)]
        window: String,
        #[arg(long)]
        tokens: Option<u64>,
        #[arg(long)]
        requests: Option<u64>,
        #[arg(long)]
        key: Option<String>,
    },
    /// Switch away at this share of a limit (0.05-1.0, default 0.9)
    Threshold { provider: String, value: f64 },
    Clear { provider: String },
}

#[derive(Subcommand)]
pub enum RouteCmd {
    /// `llmx route set hard anthropic/claude-opus-5-5 openrouter/<model>`
    Set { tier: String, targets: Vec<String> },
    Show,
}

#[derive(Subcommand)]
pub enum CooldownCmd {
    List,
    Clear {
        provider: Option<String>,
        account: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum HookCmd {
    /// UserPromptSubmit entry (reads JSON on stdin)
    Prompt,
    Install,
    Uninstall,
}
