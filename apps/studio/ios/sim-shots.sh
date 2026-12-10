#!/usr/bin/env bash
# The simulator's shots: the app installed on a booted simulator, launched
# at each page (its launch arguments, src/phone/opening.rs), and the screen saved.
#
#   apps/studio/ios/sim-shots.sh <simulator udid> <app> <out dir>
#
# Each page's log is kept beside its shot (<name>.log); the Lights page's
# carries the stage's frame time ("stage-3d: frame time").
set -euo pipefail

sim="$1" app="$2" out="$3"
mkdir -p "$out"
bundle="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$app/Info.plist")"
xcrun simctl install "$sim" "$app"

shot() {
    local name="$1" wait="$2"
    shift 2
    xcrun simctl terminate "$sim" "$bundle" >/dev/null 2>&1 || true
    xcrun simctl launch --console-pty "$sim" "$bundle" "$@" > "$out/$name.log" 2>&1 &
    local console=$!
    sleep "$wait"
    xcrun simctl io "$sim" screenshot "$out/$name.png" >/dev/null 2>&1
    xcrun simctl terminate "$sim" "$bundle" >/dev/null 2>&1 || true
    kill "$console" 2>/dev/null || true
    echo "$out/$name.png"
}

shot home 8
shot setlist 8 --setlist "Sunday Morning"
shot chart 8 --setlist "Sunday Morning" --tab chart
shot lyrics 8 --setlist "Sunday Morning" --tab lyrics --song 2
shot lights "${LIGHTS_WAIT:-40}" --setlist "Sunday Morning" --tab lights
