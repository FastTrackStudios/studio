#!/usr/bin/env bash
# The walk of #1151 for a person: an agent's lighting over MCP and what it
# reads back. The engine plays in real time and sends universe 1 as sACN
# to this machine (watch it with any sACN viewer); this script lights two
# pars red at half through `/mcp` alone, as `tests/engine.rs`
# (`an_agent_lights_a_rig_over_mcp_and_reads_it_back`) does, then prints
# `lights_read.frame` and writes `lights_read.picture` to a PNG.
#
#   devenv shell -- apps/engine/examples/light_a_rig.sh [picture.png]
#
# Needs curl and python3. Stops the engine when it's done.
set -euo pipefail
cd "$(dirname "$0")/../../.."

picture=${1:-target/light-a-rig.png}
addr=${STUDIO_ENGINE_ADDR:-127.0.0.1:7410}
export OTEL_SDK_DISABLED=${OTEL_SDK_DISABLED:-true}
export STUDIO_ENGINE="http://$addr"
profile=${PROFILE:-release-fast}
cargo build -q --profile "$profile" -p engine
engine=target/$profile/engine

"$engine" serve --addr "$addr" --output card --dmx network &
engine_pid=$!
trap 'kill $engine_pid 2>/dev/null || true' EXIT
until "$engine" status >/dev/null 2>&1; do sleep 0.2; done

# One MCP tool call; fails loudly when the engine refuses it.
tool() {
    local answer
    answer=$(curl -s -X POST "$STUDIO_ENGINE/mcp" -H 'content-type: application/json' \
        -d "{\"jsonrpc\": \"2.0\", \"id\": 1, \"method\": \"tools/call\", \"params\": {\"name\": \"$1\", \"arguments\": $2}}")
    if [[ $answer == *'"isError":true'* ]]; then
        echo "$1 refused: $answer" >&2
        exit 1
    fi
    printf '%s' "$answer"
}

session=$(mktemp -d)/lights
tool new "{\"path\": \"$session\"}" >/dev/null
tool set_metronome '{"on": false}' >/dev/null
tool add_output '{"output": {"universe": 1, "enabled": true, "kinds": [{"kind": "sacn", "priority": 100, "multicast": false, "unicast": [{"ip": [127, 0, 0, 1], "port": 5568}]}], "max_hz": 40, "keepalive_hz": 1}}' >/dev/null

# A four-channel par, two of them patched and hung, grouped as Front.
tool add_type '{"fixture_type": {"name": "Par", "modes": {"4ch": {"channels": {"footprint": 4, "channels": [[0, "Dimmer"], [1, {"ColorAdd": {"channel": "Red"}}], [2, {"ColorAdd": {"channel": "Green"}}], [3, {"ColorAdd": {"channel": "Blue"}}]]}}}, "colour": {}, "beam": {}, "confidence": "guessed"}}' >/dev/null
for par in "1 1 -1.0" "2 5 1.0"; do
    read -r chan start x <<<"$par"
    tool add_fixture "{\"fixture\": {\"chan\": $chan, \"fixture_type\": \"Par\", \"mode\": \"4ch\", \"name\": \"Par $chan\"}, \"address\": null, \"force\": true}" >/dev/null
    tool set_addresses "{\"chan\": $chan, \"addresses\": [{\"universe\": 1, \"start_channel\": $start}], \"force\": true}" >/dev/null
    tool set_placement "{\"chan\": $chan, \"placement\": {\"position\": {\"x\": $x, \"y\": 0.0, \"z\": 3.0}, \"orientation\": {\"w\": 1.0, \"x\": 0.0, \"y\": 0.0, \"z\": 0.0}}}" >/dev/null
done
tool add_fixture_group '{"group": {"name": "Front", "chans": [1, 2]}}' >/dev/null

# A red in the show's library, and a lighting item: one lane on Front, one
# clip of red at half for eight seconds.
tool set_library '{"library": {"colours": ["{\"name\": \"Red\", \"red\": 1.0, \"green\": 0.0, \"blue\": 0.0}"]}}' >/dev/null
tool add_track '{"track": {"id": 1, "name": "Lights"}}' >/dev/null
tool add_item '{"item": {"id": 1, "track": 1, "kind": "lighting", "position": 0.0, "length": 8.0}}' >/dev/null
tool edit_lighting '{"id": 1, "edit": {"edit": "add_lane", "lane": 1, "name": "Front", "index": 0}}' >/dev/null
tool edit_lighting '{"id": 1, "edit": {"edit": "set_lane_target", "lane": 1, "target": {"group": "Front"}}}' >/dev/null
tool edit_lighting '{"id": 1, "edit": {"edit": "add_clip", "clip": {"id": 1, "lane": 1, "start": 0.0, "length": 8.0, "offset": 0.0, "fade_in": 0.0, "fade_out": 0.0, "speed": 1.0, "phase": 0.0, "intensity": 0.5, "blend": "ltp", "priority": 2, "looped": false, "loop_beats": null, "muted": false, "target": null, "tracks": false, "content": {"content": "preset", "kind": "set", "name": "red at half", "palettes": {"colour": "Red", "level": 1.0}}}}}' >/dev/null

tool play '{}' >/dev/null
sleep 1

echo "lights_read.frame:"
tool frame '{}' | python3 -I -c 'import json, sys; print(json.dumps(json.loads(json.load(sys.stdin)["result"]["content"][0]["text"]), indent=2))'
tool picture '{"width": 640, "height": 360}' | python3 -I -c '
import base64, json, sys
answer = json.loads(json.load(sys.stdin)["result"]["content"][0]["text"])
open(sys.argv[1], "wb").write(base64.b64decode(answer["png_base64"]))
print("lights_read.picture:", sys.argv[1])' "$picture"
