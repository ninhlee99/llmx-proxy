use std::path::PathBuf;

pub fn home() -> PathBuf {
    dirs::home_dir().expect("no home directory")
}

/// Root folder of llmx state. Override with LLMX_HOME (tests use this).
pub fn root() -> PathBuf {
    match std::env::var_os("LLMX_HOME") {
        Some(p) => PathBuf::from(p),
        None => home().join(".config").join("llmx"),
    }
}

pub fn config_file() -> PathBuf {
    root().join("config.toml")
}
pub fn db_file() -> PathBuf {
    root().join("llmx.db")
}
pub fn pid_file() -> PathBuf {
    root().join("llmx.pid")
}
pub fn log_file() -> PathBuf {
    root().join("llmx.log")
}
pub fn profiles_dir() -> PathBuf {
    root().join("profiles")
}

pub fn ensure_root() -> anyhow::Result<()> {
    let r = root();
    std::fs::create_dir_all(&r)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&r, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
