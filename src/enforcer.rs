//! The lock loop. Spawned as a detached child process by `focus-lock start`.
//!
//! Every POLL_INTERVAL we:
//!   1. Reload session state from disk.
//!   2. Pull the current list of Brave page targets.
//!   3. Close every page target whose id is not in our allowlist.
//!   4. For every allowed URL with no live page target, reopen it and record
//!      the new target id back to state.
//!   5. Exit when end_time is reached, when state file disappears (overlay
//!      unlocked us), or when SIGTERM is received.

use crate::{brave, state};
use anyhow::{Context, Result};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const POLL_INTERVAL: Duration = Duration::from_millis(500);

pub fn run() -> Result<()> {
    // Stamp our pid into state so cmd_unlock / overlay can kill us.
    let pid = std::process::id() as i32;
    {
        let mut s = state::read()?
            .context("enforcer: no session file at startup — nothing to enforce")?;
        s.enforcer_pid = pid;
        state::write(&s)?;
    }

    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    ctrlc_handler(move || stop2.store(true, Ordering::SeqCst))?;

    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        // Read state fresh each tick — overlay may have updated target ids,
        // or unlock may have deleted the file entirely.
        let mut session = match state::read()? {
            Some(s) => s,
            None => {
                // Unlocked from outside, exit cleanly.
                break;
            }
        };
        if session.expired() {
            state::delete().ok();
            break;
        }

        let dirty = tick(&mut session)?;
        if dirty {
            // Persist updated target_ids back to disk.
            state::write(&session)?;
        }

        // Sleep but stay responsive to SIGTERM.
        let deadline = Instant::now() + POLL_INTERVAL;
        while Instant::now() < deadline {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    Ok(())
}

/// One pass over Brave's current targets. Returns true if session was mutated
/// (i.e. a tab was reopened and target_id changed).
fn tick(session: &mut state::Session) -> Result<bool> {
    // If Brave isn't reachable mid-session (user killed Brave), don't blow up.
    // Sleep until it comes back.
    if !brave::is_reachable() {
        return Ok(false);
    }
    let live = brave::list_targets()?;
    let allowed_ids: std::collections::HashSet<&str> = session
        .allowed
        .iter()
        .map(|t| t.target_id.as_str())
        .collect();

    // 1. Close any page that isn't in the allowlist.
    for t in live.iter().filter(|t| t.kind == "page") {
        if is_brave_internal(&t.url) {
            continue;
        }
        if !allowed_ids.contains(t.id.as_str()) {
            let _ = brave::close_target(&t.id);
        }
    }

    // 2. Reopen allowed tabs that have disappeared.
    let live_ids: std::collections::HashSet<&str> =
        live.iter().map(|t| t.id.as_str()).collect();

    let mut dirty = false;
    for slot in session.allowed.iter_mut() {
        if !live_ids.contains(slot.target_id.as_str()) {
            // Vanished. Reopen.
            match brave::open_url(&slot.url) {
                Ok(new_id) => {
                    slot.target_id = new_id;
                    dirty = true;
                }
                Err(_) => {
                    // Will retry next tick.
                }
            }
        }
    }

    Ok(dirty)
}

fn is_brave_internal(url: &str) -> bool {
    url.starts_with("devtools://")
        || url.starts_with("chrome-extension://")
        || url.starts_with("chrome://")
}

fn ctrlc_handler<F: Fn() + Send + 'static>(f: F) -> Result<()> {
    use nix::sys::signal::{SigAction, SigHandler, SigSet, Signal, SaFlags};
    // We use a small static channel because signal handlers must be async-safe.
    // Instead, rely on a parking_lot-free approach: a static atomic.
    static FIRED: AtomicBool = AtomicBool::new(false);
    extern "C" fn handler(_: i32) {
        FIRED.store(true, Ordering::SeqCst);
    }
    let action = SigAction::new(
        SigHandler::Handler(handler),
        SaFlags::empty(),
        SigSet::empty(),
    );
    unsafe {
        nix::sys::signal::sigaction(Signal::SIGTERM, &action)?;
        nix::sys::signal::sigaction(Signal::SIGINT, &action)?;
    }
    // Watcher thread mirrors atomic -> closure.
    thread::spawn(move || loop {
        if FIRED.load(Ordering::SeqCst) {
            f();
            break;
        }
        thread::sleep(Duration::from_millis(50));
    });
    Ok(())
}
