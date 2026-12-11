#!/usr/bin/env bash
# Redo the old engine's reference renders from a built old tree.
#
#   reference/render-old.sh <old-tree> <out-dir> [run-label] [options] [session ...]
#
# Options go to `old-engine.py render`: `--env KEY=VALUE` sets a switch in
# the engine's environment (the plain set: `--env FTS_SESSION_PREPARE=0`),
# `--full` renders with MIX_RENDER `full: true`, `--home user` uses the
# real HOME. Sessions default to the seven; `arrangements-big-chorus`
# (the "Big Chorus" arrangement made over MCP) renders only when named.
#
# <old-tree> is a checkout of FastTrackStudios/studio at 6985ad98f in
# which `just test-fixtures` has been run once: that builds
# `daw-extension` (desktop-dev, host triple) and generates every fixture
# session's media under target/<triple>/desktop-dev/fixtures/runs/, which
# this script copies (the media are never committed). See
# reference/6985ad98f/README.md for the whole procedure.
#
# Writes <out-dir>/<run-label>/<session>.wav (48 kHz, 32-bit float,
# stereo), the MIX_RENDER answer beside each as .json, and each engine's
# log. Sessions are staged in <out-dir>/work/<run-label>/. Each session
# gets its own fresh engine: private sandbox under /tmp, null audio
# device, MCP on a free loopback port, FTS_MCP_PRIVATE=1, telemetry off.
set -euo pipefail

old=${1:?usage: render-old.sh <old-tree> <out-dir> [run-label] [session ...]}
out=${2:?usage: render-old.sh <old-tree> <out-dir> [run-label] [session ...]}
run=${3:-run1}
shift $(( $# < 3 ? $# : 3 ))

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
case "$(uname -s)" in
  Darwin) triple="$(uname -m | sed 's/arm64/aarch64/')-apple-darwin" ;;
  *) triple="$(uname -m)-unknown-linux-gnu" ;;
esac
prof="$old/target/$triple/desktop-dev"
bin="$prof/daw-extension"
media="$prof/fixtures/runs"
sources="$old/crates/studio-engine/extensions/daw/tests/fixtures"

[[ -x $bin ]] || { echo "no engine at $bin: run 'just test-fixtures' in $old first" >&2; exit 2; }
[[ -d $media ]] || { echo "no generated media at $media: run 'just test-fixtures' in $old first" >&2; exit 2; }

mkdir -p "$out"
exec python3 -I "$here/old-engine.py" render \
  --bin "$bin" --sources "$sources" --media "$media" \
  --out "$out" --work "$out/work" --run "$run" "$@"
