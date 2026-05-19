use crate::paths::session_file;
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AllowedTab {
    pub target_id: String,
    pub url: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub end_time: DateTime<Utc>,
    pub allowed: Vec<AllowedTab>,
    pub enforcer_pid: i32,
    pub overlay_pid: i32,
}

impl Session {
    pub fn expired(&self) -> bool {
        Utc::now() >= self.end_time
    }
    pub fn remaining(&self) -> Duration {
        let now = Utc::now();
        if now >= self.end_time {
            Duration::ZERO
        } else {
            (self.end_time - now)
                .to_std()
                .unwrap_or(Duration::ZERO)
        }
    }
}

pub fn read() -> Result<Option<Session>> {
    let path = session_file()?;
    if !path.exists() {
        return Ok(None);
    }
    let raw = std::fs::read_to_string(&path).with_context(|| format!("read {:?}", path))?;
    let s: Session = toml::from_str(&raw).with_context(|| format!("parse {:?}", path))?;
    Ok(Some(s))
}

pub fn write(s: &Session) -> Result<()> {
    let path = session_file()?;
    let tmp = path.with_extension("toml.tmp");
    let body = toml::to_string_pretty(s)?;
    // 0o600: session file holds the enforcer PID and allowlisted URLs. Only
    // the owning user should be able to read it (or kill -9 the enforcer).
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .with_context(|| format!("open {:?}", tmp))?;
    f.write_all(body.as_bytes())
        .with_context(|| format!("write {:?}", tmp))?;
    drop(f);
    std::fs::rename(&tmp, &path).with_context(|| format!("rename {:?}", path))?;
    Ok(())
}

pub fn delete() -> Result<()> {
    let path = session_file()?;
    if path.exists() {
        std::fs::remove_file(&path).with_context(|| format!("rm {:?}", path))?;
    }
    Ok(())
}
