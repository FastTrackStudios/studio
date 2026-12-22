#!/usr/bin/env bash
# Keyflow's browser check against a real Drive node: a throwaway node on a
# spare port (never a live Drive's), its tree seeded with one song through a
# throwaway device (`drive put`), then tests/web/keyflow-check.mjs with
# DRIVE_NODE and DRIVE_PUT set: the page lists the song, opens it, makes a
# chart, edits it, reloads and sees the edit, and meets a change made elsewhere.
# Stopped and removed at the end. Nothing here touches any account or live service.
#
#   tests/web/keyflow-drive.sh <public dir> [shots dir] [port]
set -euo pipefail

public=${1:?usage: keyflow-drive.sh <public dir | http://…> [shots dir] [port]}
shots=${2:-}
port=${3:-18197}
work=$(mktemp -d "${TMPDIR:-/tmp}/keyflow-web-drive.XXXXXX")
node_pid=
stop() {
  [ -n "$node_pid" ] && kill "$node_pid" 2>/dev/null || true
  [ -n "$node_pid" ] && wait "$node_pid" 2>/dev/null || true
  rm -rf "$work"
}
trap stop EXIT

drive-node --listen "127.0.0.1:$port" --data "$work/node" --org fixture --no-iroh --no-backfill >"$work/node.log" 2>&1 &
node_pid=$!
for _ in $(seq 1 80); do curl -fs -m1 "http://127.0.0.1:$port/health" >/dev/null && break; sleep 0.25; done
curl -fs -m2 "http://127.0.0.1:$port/health" >/dev/null || { cat "$work/node.log"; exit 1; }

# The songs as files: one put in the tree now, the other kept to put as "elsewhere".
KEYFLOW_FIXTURE_OUT="$work/songs" cargo test -q -p keyflow-web-assembly -- --ignored write_the_browser_checks_songs_out >/dev/null
mkdir -p "$work/seed/Studio/Songs/Harbor Lights"
cp "$work/songs/Harbor Lights.session" "$work/seed/Studio/Songs/Harbor Lights/"
drive --dir "$work/device" init --node "ws://127.0.0.1:$port/sync" --space fixture --name seed >/dev/null
drive --dir "$work/device" put "$work/seed/Studio" >/dev/null

DRIVE_NODE="http://127.0.0.1:$port" DRIVE_PUT="drive --dir $work/device put" KEYFLOW_ELSEWHERE="$work/songs/Harbor Lights.elsewhere.session" KEYFLOW_SONGS="$work/songs" TAKE_MP3="tests/web/fixtures/keyflow-take.mp3" \
  node tests/web/keyflow-check.mjs "$public" ${shots:+"$shots"}
