use crate::paths::config_file;
use anyhow::{anyhow, Context, Result};
use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
struct Config {
    password_hash: String,
}

pub fn is_set() -> Result<bool> {
    Ok(config_file()?.exists())
}

pub fn set(plaintext: &str) -> Result<()> {
    if plaintext.is_empty() {
        return Err(anyhow!("password cannot be empty"));
    }
    let salt = SaltString::generate(&mut OsRng);
    let hash = Argon2::default()
        .hash_password(plaintext.as_bytes(), &salt)
        .map_err(|e| anyhow!("argon2 hash: {e}"))?
        .to_string();
    let cfg = Config { password_hash: hash };
    let s = toml::to_string_pretty(&cfg)?;
    let path = config_file()?;
    // 0o600: only the user can read the argon2 hash file.
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&path)
        .with_context(|| format!("open {:?}", path))?;
    f.write_all(s.as_bytes())
        .with_context(|| format!("write {:?}", path))?;
    Ok(())
}

pub fn verify(plaintext: &str) -> Result<bool> {
    let path = config_file()?;
    let raw = std::fs::read_to_string(&path).with_context(|| format!("read {:?}", path))?;
    let cfg: Config = toml::from_str(&raw)?;
    let parsed = PasswordHash::new(&cfg.password_hash).map_err(|e| anyhow!("parse hash: {e}"))?;
    Ok(Argon2::default()
        .verify_password(plaintext.as_bytes(), &parsed)
        .is_ok())
}

pub fn prompt_set_first_time() -> Result<()> {
    eprintln!("First run. Set a kill-switch password (used to end a lock early).");
    loop {
        let p1 = rpassword::prompt_password("password: ")?;
        if p1.is_empty() {
            eprintln!("empty, try again");
            continue;
        }
        let p2 = rpassword::prompt_password("confirm:  ")?;
        if p1 != p2 {
            eprintln!("mismatch, try again");
            continue;
        }
        set(&p1)?;
        eprintln!("saved.");
        return Ok(());
    }
}
