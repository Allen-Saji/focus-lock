//! One-time setup: write a user-level Brave .desktop file that includes
//! `--remote-debugging-port=9222` so every Brave launch exposes the CDP port.
//!
//! Source: `/usr/share/applications/brave-browser.desktop`
//! Target: `~/.local/share/applications/brave-browser.desktop` (XDG override)

use anyhow::{anyhow, bail, Context, Result};
use std::path::PathBuf;

const SYSTEM_DESKTOPS: &[&str] = &[
    "/usr/share/applications/brave-browser.desktop",
    "/usr/share/applications/com.brave.Browser.desktop",
];

const PORT_FLAG: &str = "--remote-debugging-port=9222";

pub fn remove_desktop_override() -> Result<()> {
    let local_apps = dirs::data_local_dir()
        .context("XDG data_local_dir")?
        .join("applications");

    let candidates = ["brave-browser.desktop", "com.brave.Browser.desktop"];
    let mut removed_any = false;
    for name in candidates {
        let path = local_apps.join(name);
        if !path.exists() {
            continue;
        }
        let raw = std::fs::read_to_string(&path).with_context(|| format!("read {:?}", path))?;
        // Only remove files we installed: must contain our port flag.
        if !raw.contains(PORT_FLAG) {
            println!(
                "skipped {:?}: present but does not contain {} (looks hand-edited; leaving it alone)",
                path, PORT_FLAG
            );
            continue;
        }
        std::fs::remove_file(&path).with_context(|| format!("rm {:?}", path))?;
        println!("removed {:?}", path);
        removed_any = true;
    }

    if !removed_any {
        println!("nothing to do: no focus-lock-installed Brave override found in {:?}", local_apps);
        return Ok(());
    }

    let _ = std::process::Command::new("update-desktop-database")
        .arg(&local_apps)
        .status();

    println!("close Brave and re-launch it to drop the --remote-debugging-port=9222 flag.");
    println!();
    println!("to also remove your password and session data, run:");
    println!("  rm -rf ~/.config/focus-lock ~/.local/state/focus-lock");
    Ok(())
}

pub fn install_desktop_override() -> Result<()> {
    let src = SYSTEM_DESKTOPS
        .iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
        .ok_or_else(|| {
            anyhow!(
                "couldn't find Brave .desktop file in {:?}",
                SYSTEM_DESKTOPS
            )
        })?;

    let local_apps = dirs::data_local_dir()
        .context("XDG data_local_dir")?
        .join("applications");
    std::fs::create_dir_all(&local_apps)?;
    let dst = local_apps.join(src.file_name().unwrap());

    let raw = std::fs::read_to_string(&src).with_context(|| format!("read {:?}", src))?;
    let patched = patch_exec_lines(&raw);
    if patched == raw {
        bail!(
            "no Exec= lines were modified — Brave .desktop format unexpected at {:?}",
            src
        );
    }
    std::fs::write(&dst, patched).with_context(|| format!("write {:?}", dst))?;

    // Update the desktop database so launchers pick it up (best-effort).
    let _ = std::process::Command::new("update-desktop-database")
        .arg(&local_apps)
        .status();

    println!("installed override at {:?}", dst);
    println!("close Brave and re-launch it (any launcher entry) to apply.");
    Ok(())
}

/// Append `--remote-debugging-port=9222` to every Exec= line that doesn't
/// already have it. Preserves any existing args (e.g. `%U`).
fn patch_exec_lines(raw: &str) -> String {
    raw.lines()
        .map(|line| {
            if !line.starts_with("Exec=") || line.contains(PORT_FLAG) {
                return line.to_string();
            }
            // Insert PORT_FLAG before %U/%F/%u/%f if present, else append.
            if let Some(idx) = line.find(" %") {
                let (head, tail) = line.split_at(idx);
                format!("{head} {PORT_FLAG}{tail}")
            } else {
                format!("{line} {PORT_FLAG}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_url_placeholder() {
        let input = "Exec=/usr/bin/brave-browser-stable %U\n";
        let out = patch_exec_lines(input);
        assert!(out.contains("--remote-debugging-port=9222 %U"));
    }

    #[test]
    fn patches_bare_exec() {
        let input = "Exec=/usr/bin/brave-browser-stable\n";
        let out = patch_exec_lines(input);
        assert!(out.contains("--remote-debugging-port=9222"));
    }

    #[test]
    fn idempotent() {
        let input = "Exec=/usr/bin/brave-browser-stable --remote-debugging-port=9222 %U\n";
        let out = patch_exec_lines(input);
        assert!(out.contains("--remote-debugging-port=9222"));
        let count = out.matches("--remote-debugging-port=9222").count();
        assert_eq!(count, 1);
    }

    #[test]
    fn leaves_non_exec_lines() {
        let input = "Name=Brave\nExec=/usr/bin/brave-browser-stable %U\n";
        let out = patch_exec_lines(input);
        assert!(out.starts_with("Name=Brave"));
    }
}
