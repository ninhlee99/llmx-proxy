//! llmx: Claude account pool with auto-switch, provider fallback, task
//! routing and a usage dashboard for AI coding agents.

mod accounts;
mod agents;
mod classify;
mod cli;
mod config;
mod daemon;
mod integrations;
mod paths;
mod proxy;
mod secrets;
mod setup;
mod stats;
mod store;
mod translate;
mod tui;
mod update;
mod util;

fn main() {
    // Exit quietly when output is piped into `head` and the like.
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    cli::main();
}
