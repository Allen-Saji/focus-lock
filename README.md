# focus-lock

A focus tool for the Brave browser on Linux. You pick a small set of tabs, set
a timer, and every other tab gets closed. New tabs you open during the session
are also closed. A floating always-on-top timer shows the remaining time. A
password is required to end the session early.

This is a friction tool, not a security boundary. See the [Limitations](#limitations)
section for what it can and cannot prevent.

## Why this exists

If you have ever opened a blog post and noticed yourself scrolling on a social
feed five minutes later, you have lived this problem. focus-lock removes the
tabs that pull you away so the only thing in front of you is the thing you
chose to work on.

## Requirements

- Linux (developed on Linux Mint)
- Brave browser, installed as a regular package (the `.desktop` launcher must
  exist at `/usr/share/applications/brave-browser.desktop` or
  `/usr/share/applications/com.brave.Browser.desktop`)
- Rust toolchain (1.75+) and `cargo` for building from source
- A Wayland or X11 session for the floating overlay window

## Install

From source:

```
git clone https://github.com/Allen-Saji/focus-lock.git
cd focus-lock
cargo install --path .
```

`cargo install` places the `focus-lock` binary in `~/.cargo/bin/`, which should
already be on your `PATH`.

To save typing, alias the binary:

```
ln -s ~/.cargo/bin/focus-lock ~/.cargo/bin/fl
```

Now `fl start`, `fl status`, and `fl unlock` work as shortcuts.

## One-time setup

Brave must be launched with `--remote-debugging-port=9222` so focus-lock can
control it. Run setup once:

```
focus-lock setup
```

This writes a user-level `.desktop` override at
`~/.local/share/applications/brave-browser.desktop` that adds the port flag to
every Brave launch. You must close Brave and reopen it from any launcher entry
for the override to take effect.

Important: this setup affects every Brave session on your machine, not just
focus-lock sessions. See [Limitations](#limitations) for the implications.

## Usage

### Start a session

```
focus-lock start
```

Opens a multi-select picker showing every open Brave tab. Pick the tabs you
want to keep. Everything else is closed when the session starts and any new
tab opened during the session is also closed.

Default duration is 30 minutes. Override with `-d`:

```
focus-lock start -d 45m
focus-lock start -d 1h30m
focus-lock start -d 90s
```

Duration syntax follows the `humantime` format: `s`, `m`, `h`, combinable.

On first run, focus-lock asks you to set a kill-switch password. This password
is hashed with argon2 and stored at `~/.config/focus-lock/config.toml`. Pick
something you can type but would not type impulsively.

### Check status

```
focus-lock status
```

Prints whether a session is active, time remaining, and the list of
allowlisted tabs.

### End a session early

```
focus-lock unlock
```

Prompts for the password. On success, the enforcer and overlay processes are
killed and the session state is deleted.

### Help

```
focus-lock --help
focus-lock <subcommand> --help
```

## How it works

focus-lock talks to Brave through the Chrome DevTools Protocol (CDP), the same
protocol the built-in devtools use. After setup, Brave listens for CDP
commands on `127.0.0.1:9222`.

When you start a session, focus-lock:

1. Lists every open page target via `GET /json`.
2. Lets you multi-select the tabs to allow.
3. Writes the allowlist and end time to a session state file.
4. Forks two background processes: the enforcer (the lock loop) and the
   overlay (the floating timer window).
5. Returns control to your shell.

The enforcer runs a poll loop with a 500 ms interval. Each tick it:

- Reads the current target list from Brave.
- Closes any page target whose id is not in the allowlist.
- For every allowlisted URL whose target id has disappeared (because you, or
  some other process, closed it), it reopens the URL in a new tab and records
  the new target id back to the session file.

The loop exits when the end time is reached, when the session file is deleted
(by `unlock`), or when the process receives `SIGTERM` or `SIGINT`.

The overlay is a small egui window that stays always-on-top, shows the
remaining time, and offers a password prompt to unlock early.

## Files focus-lock creates

| Path | Purpose |
|------|---------|
| `~/.local/share/applications/brave-browser.desktop` | Brave launcher override that adds `--remote-debugging-port=9222`. Written by `setup`. |
| `~/.config/focus-lock/config.toml` | argon2 hash of your kill-switch password. |
| `~/.local/state/focus-lock/session.toml` | Active session: end time, allowlisted tabs, enforcer PID, overlay PID. Created by `start`, deleted on session end. |
| `~/.local/state/focus-lock/overlay-position.toml` | Last position of the floating overlay window. |

## Uninstall

Step 1: remove the Brave launcher override that exposes the CDP port.

```
focus-lock teardown
```

This removes `~/.local/share/applications/brave-browser.desktop` if it was
installed by `focus-lock setup`. If the file exists but was hand-edited (does
not contain the `--remote-debugging-port=9222` flag), teardown leaves it
alone and prints a notice. Restart Brave after teardown to drop the CDP
port flag.

Step 2 (optional): remove your password and any session state.

```
rm -rf ~/.config/focus-lock ~/.local/state/focus-lock
```

Step 3: remove the binary itself.

```
cargo uninstall focus-lock
```

## Limitations

focus-lock is a commitment device, not a security boundary. A determined user
can escape without the password:

- `kill -9 <enforcer_pid>` terminates the enforcer immediately. `SIGKILL`
  cannot be trapped.
- Deleting `~/.local/state/focus-lock/session.toml` ends the session on the
  next tick.
- Editing the `end_time` in that file to a past timestamp also ends the
  session.

This is intentional. The point is to make the impulse-switch to a distraction
tab cost a few seconds of friction. If you reach the point of opening a
terminal and running `kill -9`, you have already made a real decision and the
tool gets out of your way.

### Browser-wide CDP exposure

`focus-lock setup` enables Brave's remote debugging port for every launch, not
just focus-lock sessions. Once installed, any local process on your machine
can connect to `127.0.0.1:9222` and control Brave (read tab URLs and content,
navigate, close tabs, evaluate JavaScript). The port binds to loopback only,
so remote attackers over the network are not in scope, but any program you
run locally is.

If this trade-off is not acceptable for your threat model, do not run
`focus-lock setup`. A future version may launch a dedicated Brave profile
with a random port instead of patching the global launcher.

### Platform scope

Linux + Brave only at this time. There is no Windows, macOS, Chrome, or
Firefox support yet.

## Development

```
cargo build
cargo test
cargo clippy
```

End-to-end tests:

```
bash tests/e2e.sh
```

The e2e suite requires Brave with CDP enabled and exercises start, status,
and unlock flows against a live browser.

## License

MIT. See the [LICENSE](LICENSE) file for the full text.

## Status

Early. Built in a weekend. Used daily by the author. Patches and issues
welcome.
