#!/usr/bin/env bash
# The public demo end to end on this machine (docs/apps.md, "The public demo"):
# a throwaway Drive node built with the sandbox (drive#316), a library seeded into
# it from a folder (READ ONLY: copied, never written), the sandbox forking one of its
# setlists, the three apps' bundles in three browsers, a reset.
#
#   DRIVE_NODE_BIN=<drive-node> DEMO_SOURCE=<folder with Setlists/ and Songs/> \
#     tests/web/demo-local.sh [dx dir] [shots dir] [port]
#
# It also proves the stored side: the source folder's checksum, and the node's own
# stored tree and blob folder, are the same before the guests' edits and after the reset.
set -euo pipefail

node_bin=${DRIVE_NODE_BIN:?DRIVE_NODE_BIN: a drive-node built with the sandbox}
source=${DEMO_SOURCE:?DEMO_SOURCE: a folder with Setlists/ and Songs/}
dx=${1:-target/dx}
shots=${2:-${TMPDIR:-/tmp}/demo-shots}
port=${3:-18197}
setlist=${DEMO_SETLIST:-recital}
every=${DEMO_EVERY:-60}
work=$(mktemp -d "${TMPDIR:-/tmp}/studio-demo.XXXXXX")
node_pid=
stop_node() {
  [ -n "$node_pid" ] && kill "$node_pid" 2>/dev/null || true
  [ -n "$node_pid" ] && wait "$node_pid" 2>/dev/null || true
  node_pid=
}
trap 'stop_node; rm -rf "$work"' EXIT

start_node() { # [extra flags]
  "$node_bin" --listen "127.0.0.1:$port" --data "$work/node" --org fixture --no-iroh --no-backfill "$@" >>"$work/node.log" 2>&1 &
  node_pid=$!
  for _ in $(seq 1 120); do curl -fs -m1 "http://127.0.0.1:$port/health" >/dev/null && return 0; sleep 0.25; done
  cat "$work/node.log"; exit 1
}
sum_folder() { (cd "$1" && find . -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum | cut -d' ' -f1); }
stored() { # the node's stored side: its tree (names and hashes) and its blob folder
  start_node
  local tree
  tree=$(curl -fs "http://127.0.0.1:$port/tree?space=fixture&path=Studio/Setlists" | sha256sum | cut -d' ' -f1)
  stop_node
  echo "$tree $(sum_folder "$work/node/blobs" 2>/dev/null || echo none)"
}

echo "source before: $(sum_folder "$source/Setlists")  $(sum_folder "$source/Songs")"
source_before="$(sum_folder "$source/Setlists") $(sum_folder "$source/Songs")"

# The library, as a copy put into a throwaway node's tree under Studio/.
mkdir -p "$work/files/Studio"
cp -r --reflink=auto "$source/Setlists" "$source/Songs" "$work/files/Studio/"
start_node
drive --dir "$work/device" init --node "ws://127.0.0.1:$port/sync" --space fixture --name seed >/dev/null
drive --dir "$work/device" put "$work/files/Studio" >/dev/null
sleep 3
stop_node
stored_before=$(stored)
echo "stored before: $stored_before"

# The sandbox: a node with an issuer (so a request with no sign-in is a guest) and the config.
printf '{"space":"demo","from":"fixture","setlist":"%s","every_s":%s}\n' "$setlist" "$every" >"$work/sandbox.json"
start_node --issuer http://127.0.0.1:9 --sandbox "$work/sandbox.json"
curl -fs "http://127.0.0.1:$port/sandbox/status"; echo

# The deploy's timer (`OnCalendar=*:0/5`) calling the node's local reset on the clock.
(
  while true; do
    sleep $(( every - $(date +%s) % every ))
    curl -fs -m 20 -X POST "http://127.0.0.1:$port/sandbox/reset" >/dev/null || true
  done
) &
timer_pid=$!
trap 'kill $timer_pid 2>/dev/null || true; stop_node; rm -rf "$work"' EXIT

status=0
NODE_URL="http://127.0.0.1:$port" DEMO_SPACE=demo DX="$dx" RESET="${DEMO_RESET-1}" ONLY="${DEMO_ONLY-}" node tests/web/demo-check.mjs "$shots" || status=$?
kill "$timer_pid" 2>/dev/null || true
stop_node
mkdir -p "$shots" && cp "$work/node.log" "$shots/node.log" 2>/dev/null || true

stored_after=$(stored)
echo "stored after:  $stored_after"
source_after="$(sum_folder "$source/Setlists") $(sum_folder "$source/Songs")"
echo "source after:  $source_after"
[ "$stored_before" = "$stored_after" ] && echo "ok   the node's stored tree and blobs are unchanged" || { echo "FAIL the node's stored side changed"; status=1; }
[ "$source_before" = "$source_after" ] && echo "ok   the source folder is unchanged" || { echo "FAIL the source folder changed"; status=1; }
exit $status
