use crate::{brave, password, paths, picker, setup, state};
use anyhow::{anyhow, bail, Context, Result};
use clap::{Parser, Subcommand};
use std::time::Duration;

#[derive(Parser, Debug)]
#[command(name = "focus-lock", version, about = "Lock Brave to selected tabs for a duration")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Pick allowed Brave tabs and start a lock session
    Start {
        /// Duration like "30m", "1h30m", "45s". Defaults to 30m.
        #[arg(short, long, default_value = "30m", value_parser = parse_duration)]
        duration: Duration,
    },
    /// Show whether a session is active and time remaining
    Status,
    /// End the active session early (password required)
    Unlock,
    /// One-time setup: edit Brave .desktop launcher to expose CDP port
    Setup,
    /// Remove the Brave .desktop override installed by `setup`
    Teardown,
    /// (internal) run the enforcer loop
    #[command(hide = true, name = "_enforce")]
    Enforce,
    /// (internal) run the floating overlay
    #[command(hide = true, name = "_overlay")]
    Overlay,
    /// (internal) set the kill-switch password non-interactively from stdin
    #[command(hide = true, name = "_set-password")]
    SetPassword,
}

fn parse_duration(s: &str) -> Result<Duration, String> {
    humantime::parse_duration(s).map_err(|e| format!("{e}"))
}

pub fn cmd_start(duration: Duration) -> Result<()> {
    // 1. Pre-flight: Brave reachable?
    if !brave::is_reachable() {
        bail!(
            "Brave is not reachable on http://127.0.0.1:9222.\n\
             Run `focus-lock setup` once, then restart Brave."
        );
    }

    // 2. Session already running?
    if let Some(s) = state::read()? {
        if !s.expired() {
            bail!(
                "A lock session is already active ({} remaining).\n\
                 Use `focus-lock status` or `focus-lock unlock`.",
                humantime::format_duration(s.remaining())
            );
        } else {
            // stale, clean up
            state::delete()?;
        }
    }

    // 3. First-run password setup
    if !password::is_set()? {
        password::prompt_set_first_time()?;
    }

    // 4. List tabs and pick
    let tabs = brave::list_pages()?;
    if tabs.is_empty() {
        bail!("No Brave tabs found.");
    }
    let chosen = picker::pick(&tabs)?;
    if chosen.is_empty() {
        eprintln!("nothing selected, aborting");
        return Ok(());
    }

    // 5. Write state
    let end_time = chrono::Utc::now() + chrono::Duration::from_std(duration)?;
    let s = state::Session {
        end_time,
        allowed: chosen,
        enforcer_pid: 0,  // filled by enforcer when it starts
        overlay_pid: 0,
    };
    state::write(&s)?;

    // 6. Fork enforcer + overlay
    let exe = paths::current_exe()?;
    spawn_detached(&exe, "_enforce").context("spawn enforcer")?;
    spawn_detached(&exe, "_overlay").context("spawn overlay")?;

    println!(
        "lock started for {} ({} tab{} allowlisted)",
        humantime::format_duration(duration),
        s.allowed.len(),
        if s.allowed.len() == 1 { "" } else { "s" }
    );
    Ok(())
}

pub fn cmd_status() -> Result<()> {
    match state::read()? {
        None => {
            println!("no active session");
        }
        Some(s) if s.expired() => {
            println!("no active session (stale state cleaned up)");
            state::delete()?;
        }
        Some(s) => {
            println!(
                "active: {} remaining, {} tab{} allowlisted",
                humantime::format_duration(s.remaining()),
                s.allowed.len(),
                if s.allowed.len() == 1 { "" } else { "s" }
            );
            for t in &s.allowed {
                println!("  - {} ({})", t.title, t.url);
            }
        }
    }
    Ok(())
}

pub fn cmd_unlock() -> Result<()> {
    let s = state::read()?.ok_or_else(|| anyhow!("no active session"))?;
    if s.expired() {
        state::delete()?;
        println!("session already expired, cleaned up");
        return Ok(());
    }
    if !password::is_set()? {
        bail!("no password configured (this shouldn't happen)");
    }
    use std::io::{BufRead, IsTerminal};
    let p = if std::io::stdin().is_terminal() {
        rpassword::prompt_password("password: ")?
    } else {
        let mut buf = String::new();
        std::io::stdin().lock().read_line(&mut buf)?;
        buf.trim_end_matches(['\n', '\r']).to_string()
    };
    if !password::verify(&p)? {
        bail!("wrong password");
    }
    // Kill enforcer + overlay
    use nix::sys::signal::{kill, Signal};
    use nix::unistd::Pid;
    if s.enforcer_pid > 0 {
        let _ = kill(Pid::from_raw(s.enforcer_pid), Signal::SIGTERM);
    }
    if s.overlay_pid > 0 {
        let _ = kill(Pid::from_raw(s.overlay_pid), Signal::SIGTERM);
    }
    state::delete()?;
    println!("unlocked.");
    Ok(())
}

pub fn cmd_setup() -> Result<()> {
    setup::install_desktop_override()
}

pub fn cmd_teardown() -> Result<()> {
    setup::remove_desktop_override()
}

pub fn cmd_set_password() -> Result<()> {
    use std::io::Read;
    let mut buf = String::new();
    std::io::stdin().read_to_string(&mut buf)?;
    let pw = buf.trim_end_matches(['\n', '\r']);
    password::set(pw)?;
    Ok(())
}

fn spawn_detached(exe: &std::path::Path, subcmd: &str) -> Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    let mut cmd = Command::new(exe);
    cmd.arg(subcmd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Detach: setsid so the child becomes its own session leader and survives terminal close.
    unsafe {
        cmd.pre_exec(|| {
            nix::unistd::setsid().map_err(std::io::Error::from)?;
            Ok(())
        });
    }
    let _child = cmd.spawn().with_context(|| format!("spawn {subcmd}"))?;
    Ok(())
}
