#!/usr/bin/env bash
# A tiny session, made in a running Studio over its control socket, and the
# basics checked on it: a tone on a track, two pars patched on universe 1 with
# a red look over the tone, played. For a machine with no songs on it (airlock):
#
#   studio <folder> --headless --keep --dmx-to 127.0.0.1:15568 &
#   scripts/desktop/smoke-session.sh <studio> <control socket> <folder>
#
# <studio> is the program (target/release-fast/studio, or
# /Applications/<Title>.app/Contents/MacOS/studio); the socket is the one
# Studio printed ("control socket …"). Needs python3 for the tone.
set -euo pipefail

studio="${1:?usage: smoke-session.sh <studio> <control socket> <session folder>}"
socket="${2:?control socket}"
folder="${3:?session folder}"
export OTEL_SDK_DISABLED=true RUST_LOG=error

do_() { "$studio" do "$@" --socket "$socket"; }

mkdir -p "$folder/Media"
tone="$(cd "$folder/Media" && pwd)/tone.wav"
python3 - "$tone" <<'PY'
import math, struct, sys, wave
rate = 48000
with wave.open(sys.argv[1], "wb") as w:
    w.setnchannels(1); w.setsampwidth(2); w.setframerate(rate)
    w.writeframes(b"".join(struct.pack("<h", int(8000 * math.sin(2 * math.pi * 440 * n / rate))) for n in range(rate * 8)))
PY

echo "== following (read.get_following)"
do_ read.get_following

echo "== a track with an 8 s tone"
do_ add_track --json '{"track":{"id":1,"name":"Tone"}}'
do_ add_item --json "{\"item\":{\"id\":1,\"track\":1,\"kind\":\"audio\",\"position\":0,\"length\":8,\"data\":{\"source\":\"$tone\"}}}"

echo "== two pars on universe 1, a red look over the tone"
do_ fixture.add_type --json '{"fixture_type":{"name":"Par","modes":{"4ch":{"channels":{"footprint":4,"channels":[[0,"Dimmer"],[1,{"ColorAdd":{"channel":"Red"}}],[2,{"ColorAdd":{"channel":"Green"}}],[3,{"ColorAdd":{"channel":"Blue"}}]]}}},"colour":{},"beam":{},"confidence":"guessed"}}'
for p in "1 1 -1.0" "2 5 1.0"; do
    read -r chan start x <<<"$p"
    do_ patch.add_fixture --json "{\"fixture\":{\"chan\":$chan,\"fixture_type\":\"Par\",\"mode\":\"4ch\",\"name\":\"Par $chan\"},\"address\":null,\"force\":true}"
    do_ patch.set_addresses --json "{\"chan\":$chan,\"addresses\":[{\"universe\":1,\"start_channel\":$start}],\"force\":true}"
    do_ patch.set_placement --json "{\"chan\":$chan,\"placement\":{\"position\":{\"x\":$x,\"y\":0.0,\"z\":3.0},\"orientation\":{\"w\":1.0,\"x\":0.0,\"y\":0.0,\"z\":0.0}}}"
done
do_ patch.add_fixture_group --json '{"group":{"name":"Front","chans":[1,2]}}'
do_ show.set_library --json '{"library":{"colours":["{\"name\": \"Red\", \"red\": 1.0, \"green\": 0.0, \"blue\": 0.0}"]}}'
do_ add_track --json '{"track":{"id":2,"name":"Lights"}}'
do_ add_item --json '{"item":{"id":2,"track":2,"kind":"lighting","position":0.0,"length":8.0}}'
do_ lighting_item.edit_lighting --json '{"id":2,"edit":{"edit":"add_lane","lane":1,"name":"Front","index":0}}'
do_ lighting_item.edit_lighting --json '{"id":2,"edit":{"edit":"set_lane_target","lane":1,"target":{"group":"Front"}}}'
do_ lighting_item.edit_lighting --json '{"id":2,"edit":{"edit":"add_clip","clip":{"id":1,"lane":1,"start":0.0,"length":8.0,"offset":0.0,"fade_in":0.0,"fade_out":0.0,"speed":1.0,"phase":0.0,"intensity":0.5,"blend":"ltp","priority":2,"looped":false,"loop_beats":null,"muted":false,"target":null,"tracks":false,"content":{"content":"preset","kind":"set","name":"red at half","palettes":{"colour":"Red","level":1.0}}}}}'

echo "== play"
do_ transport.set_metronome on=false
do_ transport.play
