#!/usr/bin/env bash
# Each web app opening a library as big as a real one (tests/web/open-large.mjs):
# a throwaway Drive node on a spare port (never a live Drive's) holding the
# made-up library plus ~23,000 folders of bulk (tests/web/scale-library.py), each
# app's bundle served in front of it, the page opened on /home at a desktop's and a
# phone's width. Stopped and removed at the end.
#
#   tests/web/open-large.sh <dx folder: target/dx> [shots dir] [port]
set -euo pipefail

dx=${1:?usage: open-large.sh <target/dx> [shots dir] [port]}
shots=${2:-/tmp/open-large-shots}
port=${3:-18197}
root=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/studio-web-large.XXXXXX")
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

STUDIO_WEB_FIXTURE_OUT="$work/files" cargo test -q -p studio-web -- --ignored write_the_made_up_library_out >/dev/null
python3 -I "$root/tests/web/scale-library.py" "$work/files"
drive --dir "$work/device" init --node "ws://127.0.0.1:$port/sync" --space fixture --name seed >/dev/null
drive --dir "$work/device" put "$work/files/Studio" >/dev/null

status=0
for pair in session:session-web ignition:ignition-web signal:signal-web-app; do
  node "$root/tests/web/open-large.mjs" "$dx/${pair##*:}/release/web/public" "http://127.0.0.1:$port" "$shots" "${pair%%:*}" || status=1
done
exit $status
