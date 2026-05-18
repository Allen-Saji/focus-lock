use anyhow::{Context, Result};
use std::path::PathBuf;

pub fn config_dir() -> Result<PathBuf> {
    let base = dirs::config_dir().context("no XDG config dir")?;
    let dir = base.join("focus-lock");
    std::fs::create_dir_all(&dir).with_context(|| format!("mkdir {:?}", dir))?;
    Ok(dir)
}

pub fn state_dir() -> Result<PathBuf> {
    let base = dirs::state_dir()
        .or_else(dirs::data_local_dir)
        .context("no XDG state dir")?;
    let dir = base.join("focus-lock");
    std::fs::create_dir_all(&dir).with_context(|| format!("mkdir {:?}", dir))?;
    Ok(dir)
}

pub fn config_file() -> Result<PathBuf> {
    Ok(config_dir()?.join("config.toml"))
}

pub fn session_file() -> Result<PathBuf> {
    Ok(state_dir()?.join("session.toml"))
}

pub fn overlay_pos_file() -> Result<PathBuf> {
    Ok(state_dir()?.join("overlay-position.toml"))
}

pub fn current_exe() -> Result<PathBuf> {
    std::env::current_exe().context("current_exe")
}
