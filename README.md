# focus-lock

Lock your Brave browser to a set of allowlisted tabs for a fixed duration.
Floating always-on-top timer. Password kill switch. Auto-reopens any allowed
tab you try to close. Blocks every new tab and window.

Linux Mint, Brave (Chromium-based), Rust.

## One-time setup

Brave must be launched with `--remote-debugging-port=9222`. The first
`focus-lock setup` writes a user-level `.desktop` override so every Brave
launch from now on exposes the CDP port.

```
focus-lock setup
```

## Usage

```
focus-lock start                 # interactive picker + 30 min default
focus-lock start -d 45m
focus-lock status
focus-lock unlock                # password prompt
```

## How it works

- Talks to Brave over Chrome DevTools Protocol (port 9222).
- Snapshots the target IDs and URLs you select.
- Subscribes to `Target.targetCreated` -> closes anything not allowlisted.
- Subscribes to `Target.targetDestroyed` -> reopens allowed tabs from their
  saved URL, updates the target ID.
- Sleeps until the timer expires.

Nuclear exit: `pkill focus-lock` from any terminal. Terminal stays
accessible by design.
