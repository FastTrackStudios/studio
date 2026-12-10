#!/usr/bin/env bash
# The browser check against a real Drive node: a throwaway node on a spare
# port (never a live Drive's), its tree seeded with the made-up library
# through a throwaway device (`drive put`), then tests/web/check.mjs with
# DRIVE_NODE and DRIVE_PUT set. Stopped and removed at the end.
#
#   tests/web/drive-fixture.sh <public dir> [shots dir] [port]
set -euo pipefail

public=${1:?usage: drive-fixture.sh <public dir> [shots dir] [port]}
shots=${2:-}
port=${3:-18196}
work=$(mktemp -d "${TMPDIR:-/tmp}/studio-web-drive.XXXXXX")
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

# The made-up library as files, put into the node's tree under Studio/.
STUDIO_WEB_FIXTURE_OUT="$work/files" cargo test -q -p studio-web -- --ignored write_the_made_up_library_out >/dev/null
drive --dir "$work/device" init --node "ws://127.0.0.1:$port/sync" --space fixture --name seed >/dev/null
drive --dir "$work/device" put "$work/files/Studio" >/dev/null

DRIVE_NODE="http://127.0.0.1:$port" DRIVE_PUT="drive --dir $work/device put" node tests/web/check.mjs "$public" ${shots:+"$shots"}
