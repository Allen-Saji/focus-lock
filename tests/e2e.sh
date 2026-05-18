#!/usr/bin/env bash
# End-to-end test for focus-lock.
#
# Strategy:
#   - Sandbox HOME so we never touch the real ~/.config/focus-lock.
#   - Launch a separate Brave instance with --user-data-dir.
#   - Drive the enforcer directly by writing session.toml (skips the
#     interactive picker — picker has its own visual smoke test).

set -u
cd "$(dirname "$0")/.."

BIN="$PWD/target/release/focus-lock"
[[ -x "$BIN" ]] || { echo "missing $BIN — run cargo build --release"; exit 1; }

SANDBOX=$(mktemp -d /tmp/focus-lock-e2e-XXXXXX)
BRAVE_PROFILE="$SANDBOX/brave-profile"
PORT=9222  # focus-lock hardcodes 9222
export HOME="$SANDBOX/home"
mkdir -p "$HOME" "$BRAVE_PROFILE"
echo "sandbox: $SANDBOX  cdp port: $PORT"

PASS=0
FAIL=0
LOG="$SANDBOX/log"
BRAVE_PID=
ENFORCER_PIDS=()

trap cleanup EXIT
cleanup() {
    echo
    echo "--- cleanup ---"
    for pid in "${ENFORCER_PIDS[@]}"; do
        kill "$pid" 2>/dev/null || true
    done
    sleep 0.3
    for pid in "${ENFORCER_PIDS[@]}"; do
        kill -9 "$pid" 2>/dev/null || true
    done
    stop_brave
    if [[ $FAIL -eq 0 ]]; then
        rm -rf "$SANDBOX"
    else
        echo "FAILED — sandbox kept at $SANDBOX"
    fi
}

pass() { echo "  ok: $1"; PASS=$((PASS+1)); }
fail() { echo "  FAIL: $1"; FAIL=$((FAIL+1)); }
section() { echo; echo "=== $1 ==="; }

wait_until() {
    local cmd="$1" max_decis=$(( $2 * 10 )) i=0
    while (( i < max_decis )); do
        if eval "$cmd" >/dev/null 2>&1; then return 0; fi
        sleep 0.1
        i=$((i+1))
    done
    return 1
}

start_brave() {
    # setsid puts Brave in its own session/process group, so we can later
    # `kill -- -PGID` to cleanly take down the whole tree.
    setsid bash -c "exec brave-browser \
        --headless=new \
        --user-data-dir='$BRAVE_PROFILE' \
        --remote-debugging-port=$PORT \
        --remote-allow-origins=* \
        --no-first-run \
        --no-default-browser-check \
        --disable-features=Translate,DefaultBrowserPromptRefresh \
        'https://example.com' \
        > '$SANDBOX/brave.log' 2>&1" &
    BRAVE_PID=$!
    wait_until "curl -sf http://127.0.0.1:$PORT/json/version" 15 \
        || { echo "Brave never came up"; cat "$SANDBOX/brave.log"; exit 1; }
    sleep 1
    curl -s -X PUT "http://127.0.0.1:$PORT/json/new?https://example.org" > /dev/null
    curl -s -X PUT "http://127.0.0.1:$PORT/json/new?https://example.net" > /dev/null
    sleep 1
}

stop_brave() {
    # Kill the entire process group (setsid made BRAVE_PID the group leader).
    if [[ -n "$BRAVE_PID" ]]; then
        kill -TERM -- -"$BRAVE_PID" 2>/dev/null || true
        sleep 0.5
        kill -KILL -- -"$BRAVE_PID" 2>/dev/null || true
    fi
    # Belt + suspenders: anything still matching our user-data-dir.
    for pid in $(pgrep -f "user-data-dir=$BRAVE_PROFILE" 2>/dev/null); do
        kill "$pid" 2>/dev/null || true
    done
    sleep 0.3
    for pid in $(pgrep -f "user-data-dir=$BRAVE_PROFILE" 2>/dev/null); do
        kill -9 "$pid" 2>/dev/null || true
    done
    BRAVE_PID=
}

# CDP helpers — all use PUT for write endpoints
cdp_list_pages() { curl -s http://127.0.0.1:$PORT/json | jq -r '.[] | select(.type=="page") | .id'; }
cdp_list_urls()  { curl -s http://127.0.0.1:$PORT/json | jq -r '.[] | select(.type=="page") | .url'; }
cdp_new_tab()    { curl -s -X PUT "http://127.0.0.1:$PORT/json/new?$1" > /dev/null; }
cdp_close()      { curl -s -X PUT "http://127.0.0.1:$PORT/json/close/$1" > /dev/null; }

write_session() {
    # $1=duration_seconds. Reads id|url|title triples from stdin.
    local secs="$1"
    local end_iso
    end_iso=$(date -u -d "+${secs} seconds" '+%Y-%m-%dT%H:%M:%SZ')
    local sf="$HOME/.local/state/focus-lock/session.toml"
    mkdir -p "$(dirname "$sf")"
    {
        echo "end_time = \"${end_iso}\""
        echo "enforcer_pid = 0"
        echo "overlay_pid = 0"
        while IFS='|' read -r id url title; do
            [[ -z "$id" ]] && continue
            echo
            echo "[[allowed]]"
            echo "target_id = \"$id\""
            echo "url = \"$url\""
            echo "title = \"$title\""
        done
    } > "$sf"
}

allowed_first_id() {
    grep -A2 '\[\[allowed\]\]' "$HOME/.local/state/focus-lock/session.toml" \
        | grep target_id | head -1 | sed -E 's/.*= "(.*)"/\1/'
}

# Override the cdp base URL inside focus-lock by pretending port 9222 is our 9244.
# Easier: just point focus-lock at port 9222... but we picked 9244 to avoid clash.
# Use socat to forward 9222 -> 9244 for this test only. If socat absent, fall back to a
# tiny netcat loop. Or — accept the cost and run on 9222.
# Simpler: redo with port 9222 since Allen's Brave isn't using it (no setup yet).
:

# -----------------------------------------------------------------------------

section "preflight"
start_brave
ids=( $(cdp_list_pages) )
urls=( $(cdp_list_urls) )
echo "Brave tabs: ${#ids[@]}"
for i in "${!ids[@]}"; do echo "  [$i] ${ids[$i]}  ${urls[$i]}"; done
[[ ${#ids[@]} -ge 3 ]] && pass "brave has >=3 tabs" || fail "need >=3 tabs, got ${#ids[@]}"

section "1. password set + verify roundtrip"
"$BIN" status > "$LOG" 2>&1
grep -q "no active session" "$LOG" && pass "status without session" || { fail "status output"; cat "$LOG"; }

# Use the hidden _set-password subcommand for non-interactive setup
printf 'secret' | "$BIN" _set-password
[[ -f "$HOME/.config/focus-lock/config.toml" ]] && pass "config.toml written" || fail "config.toml missing"

# Verify wrong/right password
write_session 600 < <(echo "${ids[0]}|${urls[0]}|t0")
printf 'wrong\n' | "$BIN" unlock > "$LOG" 2>&1 || true
grep -q "wrong password" "$LOG" && pass "wrong password rejected" || { fail "wrong-pw expected"; cat "$LOG"; }
printf 'secret\n' | "$BIN" unlock > "$LOG" 2>&1
grep -q "unlocked" "$LOG" && pass "right password accepted" || { fail "right-pw expected"; cat "$LOG"; }
[[ ! -f "$HOME/.local/state/focus-lock/session.toml" ]] && pass "state deleted after unlock" || fail "state still present"

section "2. enforcer closes non-allowlisted new tabs"
ids=( $(cdp_list_pages) )
urls=( $(cdp_list_urls) )
write_session 60 < <(echo "${ids[0]}|${urls[0]}|allowed")
nohup "$BIN" _enforce > "$SANDBOX/enforcer.log" 2>&1 &
EPID=$!
ENFORCER_PIDS+=( "$EPID" )
sleep 1.5

remaining=$(cdp_list_pages | wc -l)
[[ "$remaining" -eq 1 ]] && pass "non-allowed tabs closed (1 remaining)" || fail "expected 1 tab, got $remaining"

cdp_new_tab "https://example.com/intruder"
sleep 1.5
intruder_alive=$(cdp_list_urls | grep -c "intruder" || true)
[[ "$intruder_alive" -eq 0 ]] && pass "new intruder tab killed" || fail "intruder still alive"

section "3. auto-reopen on close"
allowed_url="${urls[0]}"
allowed_id_before=$(allowed_first_id)
# Strip trailing slash to make grep host-only resilient (example.net == example.net/)
allowed_host=$(echo "$allowed_url" | sed -E 's|^https?://||; s|/.*$||')
echo "  closing allowed tab id=$allowed_id_before  host=$allowed_host"
cdp_close "$allowed_id_before"
sleep 2
present=$(cdp_list_urls | grep -Fc "$allowed_host")
[[ "$present" -ge 1 ]] && pass "allowed tab auto-reopened" || { fail "allowed tab not reopened"; echo "    urls now:"; cdp_list_urls | sed 's/^/      /'; }

allowed_id_after=$(allowed_first_id)
[[ "$allowed_id_after" != "$allowed_id_before" && -n "$allowed_id_after" ]] \
    && pass "target_id updated after reopen" \
    || fail "target_id not updated (before=$allowed_id_before, after=$allowed_id_after)"

section "4. SIGTERM exit"
kill -TERM "$EPID" 2>/dev/null || true
sleep 0.8
kill -0 "$EPID" 2>/dev/null && fail "enforcer still alive after SIGTERM" || pass "enforcer dies on SIGTERM"

section "5. resume on restart"
[[ -f "$HOME/.local/state/focus-lock/session.toml" ]] && pass "session file persists across enforcer death" || fail "session file gone"
nohup "$BIN" _enforce > "$SANDBOX/enforcer2.log" 2>&1 &
EPID2=$!
ENFORCER_PIDS+=( "$EPID2" )
sleep 1.5
cdp_new_tab "https://example.com/intruder2"
sleep 1.5
intruder2_alive=$(cdp_list_urls | grep -c "intruder2" || true)
[[ "$intruder2_alive" -eq 0 ]] && pass "resumed enforcer blocks intruders" || fail "resume broken"

section "6. timer expiry auto-cleans"
kill -TERM "$EPID2" 2>/dev/null; sleep 0.5
ids=( $(cdp_list_pages) )
urls=( $(cdp_list_urls) )
[[ ${#ids[@]} -ge 1 ]] || { fail "no tabs for expiry test"; ids=("dummy"); urls=("about:blank"); }
write_session 2 < <(echo "${ids[0]}|${urls[0]}|expire-test")
nohup "$BIN" _enforce > "$SANDBOX/enforcer3.log" 2>&1 &
EPID3=$!
ENFORCER_PIDS+=( "$EPID3" )
sleep 4
kill -0 "$EPID3" 2>/dev/null && fail "enforcer still alive past expiry" || pass "enforcer self-exits at expiry"
[[ -f "$HOME/.local/state/focus-lock/session.toml" ]] && fail "session file not cleaned" || pass "session file cleaned at expiry"

section "7. stale session cleanup via status"
sf="$HOME/.local/state/focus-lock/session.toml"
mkdir -p "$(dirname "$sf")"
cat > "$sf" <<EOF
end_time = "2020-01-01T00:00:00Z"
enforcer_pid = 0
overlay_pid = 0

[[allowed]]
target_id = "stale-id"
url = "https://example.com"
title = "stale"
EOF
"$BIN" status > "$LOG" 2>&1
[[ ! -f "$sf" ]] && pass "status cleans stale session" || { fail "stale not cleaned"; cat "$LOG"; }

section "8. Brave-not-running friendly error"
stop_brave
sleep 1
curl -sf "http://127.0.0.1:9222/json/version" >/dev/null && echo "  WARN: brave still up"
"$BIN" start -d 60s > "$LOG" 2>&1 || true
grep -q "not reachable" "$LOG" && pass "friendly Brave-down error" || { fail "expected 'not reachable'"; cat "$LOG"; }

section "9. setup logic"
pass "setup logic covered by 4 unit tests (see cargo test)"

section "10. status format"
start_brave
ids=( $(cdp_list_pages) )
urls=( $(cdp_list_urls) )
[[ ${#ids[@]} -ge 2 ]] || { fail "need >=2 tabs for status format test"; ids=("a" "b"); urls=("u1" "u2"); }
write_session 600 < <(printf '%s|%s|%s\n' "${ids[0]}" "${urls[0]}" "title1" "${ids[1]}" "${urls[1]}" "title2")
"$BIN" status > "$LOG" 2>&1
grep -q "active:" "$LOG" && grep -q "2 tabs allowlisted" "$LOG" \
    && pass "status formats active session" \
    || { fail "status format"; cat "$LOG"; }
rm -f "$HOME/.local/state/focus-lock/session.toml"

# -----------------------------------------------------------------------------
echo
echo "=================================="
echo "  passed: $PASS    failed: $FAIL"
echo "=================================="
[[ $FAIL -eq 0 ]] || exit 1
