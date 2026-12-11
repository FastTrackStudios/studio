#!/usr/bin/env bash
# Look at the window without touching anyone's desktop: Studio in an
# isolated, headless Loft test session (loft-dev), fullscreen, and shots of
# it. One person fills the screen; two people get a side-by-side split, each
# fullscreen on half (two outputs, You on the left, Guest on the right).
#
#   apps/studio/docs/look.sh start [1|2]          the session (1 or 2 halves)
#   apps/studio/docs/look.sh run <folder> [args]  `just studio <folder>` in it, fullscreen
#   apps/studio/docs/look.sh shot <out.png> [--max N | --zoom X,Y,W,H]
#   apps/studio/docs/look.sh input <loft-input args…>  click / drag / key / script
#   apps/studio/docs/look.sh stop
#
# Needs a Loft checkout (LOFT, default the owner's) for loft-dev, loft-shot
# and loft-input. Only this script's session is driven: its niri, its shell,
# its windows. The session's shell may lock itself (it follows logind's
# lock); `unlock` uses the shell's dev-session hook, which needs no password
# and works only in a dev session.
set -euo pipefail

NAME=${LOOK_SESSION:-studio-look}
LOFT=${LOFT:-/run/media/Development/codys-wright/loft}
STATE="$XDG_RUNTIME_DIR/loft-dev-$NAME"
HERE=$(cd "$(dirname "$0")/../../.." && pwd)

tool() { nix run --quiet "$LOFT#$1" -- "${@:2}"; }

session_env() { set -a; . "$STATE/session.env"; set +a; }

niri() { session_env; "$(readlink -f "/proc/$NIRI_PID/exe")" "$@"; }

unlock() {
  ( session_env
    for p in $(pgrep -f "quickshell --path $LOFT/src" || true); do
      tr '\0' '\n' < "/proc/$p/environ" 2>/dev/null | grep -qx "LOFT_SESSION=$NAME" || continue
      "$(readlink -f "/proc/$p/exe")" ipc --pid "$p" call lock devUnlock >/dev/null || true
    done )
}

window_id() {
  niri msg -j windows | python3 -I -c '
import json, sys
print(next(w["id"] for w in json.load(sys.stdin) if w["title"] == sys.argv[1]))' "$1"
}

# Fullscreen every Studio window: the first on the left output, the next on the right.
arrange() {
  unlock
  local outputs=(headless-1 headless-2) n=0
  for title in "Studio" "Studio — Guest"; do
    local id; id=$(window_id "$title" 2>/dev/null) || continue
    niri msg action focus-window --id "$id"
    niri msg action move-window-to-monitor "${outputs[$n]:-headless-1}" 2>/dev/null || true
    niri msg action fullscreen-window --id "$id"
    n=$((n + 1))
  done
}

case "${1:-}" in
  start)
    halves=${2:-1}
    size=1600x1000; [ "$halves" = 2 ] && size=800x1000,800x1000
    nohup nix run --quiet "$LOFT#dev" -- --session "$NAME" --outputs "$size" "$LOFT" > "/tmp/$NAME.log" 2>&1 &
    for _ in $(seq 1 300); do [ -f "$STATE/session.env" ] && break; sleep 0.2; done
    # Keep it from idling into its lock (wlinhibit holds an idle inhibitor).
    ( session_env; unset DISPLAY; nohup nix run --quiet nixpkgs#wlinhibit > "/tmp/$NAME-inhibit.log" 2>&1 & )
    echo "session $NAME ($size)" ;;
  run)
    shift
    ( session_env; unset DISPLAY; cd "$HERE"
      OTEL_SDK_DISABLED=true RUST_LOG=warn nohup direnv exec . just studio "$@" > "/tmp/$NAME-studio.log" 2>&1 & )
    # Wait for the windows (bounded), then fullscreen them.
    for _ in $(seq 1 600); do window_id "Studio" >/dev/null 2>&1 && break; sleep 0.2; done
    sleep 2; arrange ;;
  arrange) arrange ;;
  unlock) unlock ;;
  shot) shift; unlock; tool shot --session "$NAME" --out "$1" "${@:2}" ;;
  input) shift; unlock; tool input --session "$NAME" "$@" ;;
  stop) tool dev --stop "$NAME" ;;
  *) sed -n '2,20p' "$0"; exit 2 ;;
esac
