#!/usr/bin/env bash
# Watch a session's light show in the 3D viewer: the engine plays the
# session (its lighting items evaluated live) and sends its DMX as sACN to
# this machine; visualizer-3d shows what arrives. The viewer's only input is
# the wire, so what it shows is what the engine sent.
#
#   scripts/watch-show.sh [session folder] [venue folder] [from seconds]
#
# Defaults: Out of the Black, imported from old Studio's show into
# target/watch/Out Of The Black, at Room 138. Run inside the dev shell
# (`devenv shell -- scripts/watch-show.sh`). The engine plays on the sound
# card: the session has no audio, so it plays silence. Stop with Ctrl-C;
# the engine and viewer stop with it.
set -euo pipefail
cd "$(dirname "$0")/.."

data=features/lighting/shared/lighting-data/data
session=${1:-target/watch/Out Of The Black}
venue=${2:-$data/venues/room138-cbu}
from=${3:-0}
export OTEL_SDK_DISABLED=${OTEL_SDK_DISABLED:-true}
addr=${STUDIO_ENGINE_ADDR:-127.0.0.1:7410}
export STUDIO_ENGINE="http://$addr"

# Optimised, so the engine keeps 40 frames a second and the viewer is smooth.
profile=${PROFILE:-release-fast}
cargo build -q --profile "$profile" -p engine -p visualizer-3d
cargo build -q -p show-import --example import_old_song
engine=target/$profile/engine

if [ -z "${1:-}" ] && [ ! -e "$session/Out Of The Black.session" ]; then
    mkdir -p "$session"
    cargo run -q -p show-import --example import_old_song -- \
        "$data" jt-recital/out-of-the-black room138-cbu "$session/Out Of The Black.session"
fi

"$engine" serve --addr "$addr" --output card --dmx network &
engine_pid=$!
trap 'kill $engine_pid ${viewer_pid:-} 2>/dev/null || true' EXIT
until "$engine" status >/dev/null 2>&1; do sleep 0.2; done

"$engine" open "$(cd "$session" && pwd)"
# Universe 1, as sACN to this machine only.
"$engine" do transport.set_metronome on=false
"$engine" do dmx_output.add_output \
    'output={"universe":1,"enabled":true,"kinds":[{"kind":"sacn","priority":100,"multicast":false,"unicast":[{"ip":[127,0,0,1],"port":5568}]}],"max_hz":40,"keepalive_hz":1}'

# Fixture models (GDTF) and the band and props, from old Studio's tree when
# it's on this machine: VISUALIZER_3D_OLD=<old Studio checkout>.
viz_args=()
old=${VISUALIZER_3D_OLD:-/Volumes/build-disk/development/wt/studio-parity-6985ad98f}
if [ -d "$old/crates/studio-engine/lighting/data/gdtf" ]; then
    viz_args+=(--gdtf-dir "$old/crates/studio-engine/lighting/data/gdtf" --assets "$old/crates/studio-connect/views/lighting/viz/assets")
fi
"target/$profile/visualizer-3d" --venue "$venue" "${viz_args[@]}" &
viewer_pid=$!
"$engine" seek "$from"
"$engine" play
wait "$viewer_pid"
