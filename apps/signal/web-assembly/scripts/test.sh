#!/usr/bin/env bash
# Signal in the browser, tested end to end:
#  1. the native null tests (tests/null.rs), writing each case as a fixture;
#  2. the wasm module, built for the worklet;
#  3. node: every fixture through the wasm, against the native output (js/test/null.mjs);
#  4. a headless Chromium (driven over DevTools, js/test/browser.mjs): fixtures
#     through the 'signal-rig' worklet in an OfflineAudioContext (js/test/browser.html).
#
# SIGNAL_WEB_CAPTURE=<a .nam> adds a real capture to every step (none is in the repo).
#
#   apps/signal/web-assembly/scripts/test.sh [chrome binary]
#
# CHROME defaults to Playwright's headless shell. The server is this
# script's own, stopped by its pid when the script ends.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
root="$(cd "$here/../../.." && pwd)"
work="$(mktemp -d)"
server=""
cleanup() { [ -n "$server" ] && kill "$server" 2>/dev/null; rm -rf "$work"; }
trap cleanup EXIT
chrome="${1:-${CHROME:-$(ls -d "$HOME"/.cache/ms-playwright/chromium_headless_shell-*/chrome-headless-shell-linux64/chrome-headless-shell 2>/dev/null | tail -1)}}"

cd "$root"
mkdir -p "$work/site/fixtures"
echo "== native null tests"
cargo test -p signal-web 2>&1 | grep -E "test result|panicked"
SIGNAL_WEB_FIXTURES="$work/site/fixtures" cargo test -p studio-engine --lib web_fixtures:: -- --nocapture 2>&1 | grep -E "peak|test result|panicked"
echo "== wasm"
cargo build -p signal-web --target wasm32-unknown-unknown --release 2>&1 | grep -E "^error|Finished"
wasm="$root/target/wasm32-unknown-unknown/release/signal_web.wasm"
ls -l "$wasm" | awk '{print "signal_web.wasm:", $5, "bytes"}'
echo "== node: wasm against native"
node "$here/js/test/null.mjs" "$wasm" "$work/site/fixtures"

if [ -n "${SIGNAL_WEB_CAPTURE:-}" ]; then
  echo "== a real capture's cost"
  node "$here/js/test/bench.mjs" "$wasm" "$SIGNAL_WEB_CAPTURE" 10
fi

echo "== headless browser"
cp "$wasm" "$here"/js/*.js "$here/js/test/browser.html" "$work/site/"
port=$((20000 + RANDOM % 20000))
python3 -m http.server "$port" --bind 127.0.0.1 --directory "$work/site" >/dev/null 2>&1 &
server=$!
sleep 1
for case in profile nam amp-sim reverb; do
  echo "-- $case"
  node "$here/js/test/browser.mjs" "$chrome" "http://127.0.0.1:$port/browser.html?case=$case" 120
done
