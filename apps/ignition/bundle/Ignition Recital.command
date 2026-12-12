#!/bin/bash
# Ignition for JT's Senior Recital on voyager: the lights alone, following
# Ableton Live on this Mac (Studio Link), each song's light show, the busk,
# DMX over USB, the 3D stage, and the lights' link for the phone (port 47710).
# Shipped beside Ignition.app by scripts/bundle/macos.sh (APP=ignition);
# docs/ignition/show-day.md is the day's guide.
#
# The app: /Applications/Ignition.app once installed, else the Ignition.app
# beside this file (a staged build in studio-builds/ignition-<commit>/).
# Its log: ~/Library/Logs/studio/ignition-recital.log
#
# One app at a time: Ignition and Studio both take Live's follow, the USB
# DMX port and port 47710, so this refuses to start while Studio runs.
# Studio stays installed as the backup (/Applications/Studio.app).
set -u
here="$(cd "$(dirname "$0")" && pwd)"
APP=/Applications/Ignition.app
[ -x "$APP/Contents/MacOS/ignition" ] || APP="$here/Ignition.app"
LOG="$HOME/Library/Logs/studio/ignition-recital.log"
DATA="/Volumes/dev-drive/studio-data/recital"
DMX="/dev/cu.usbserial-B003M6ML"
stop() { echo "$1"; read -r -p "Press Return to close." _; exit 1; }

# By exact program path, never by name alone (a `studio` elsewhere isn't it),
# and Ignition only as the app runs (`ignition --…` or bare), never an `ignition mcp` client.
pgrep -f '^/Applications/Studio.app/Contents/MacOS/studio( |$)' >/dev/null \
    && stop "Studio is running. Quit Studio first: Ignition and Studio share Live's follow, the DMX USB port and the lights' link."
pgrep -f '/Ignition.app/Contents/MacOS/ignition( --|$)' >/dev/null && stop "Ignition is already running."
[ -x "$APP/Contents/MacOS/ignition" ] || stop "No Ignition at /Applications/Ignition.app or $here/Ignition.app"
[ -d "$DATA/Songs" ] || stop "The recital's songs aren't at $DATA/Songs (is dev-drive mounted?)"
# Always asked for: a port that isn't there is looked for again every second
# (dmx-artnet's usb link), so plugging the interface in later is enough.
[ -e "$DMX" ] || echo "WARNING: no USB DMX at $DMX yet: plug the interface in (Ignition finds it within a second)."

mkdir -p "$(dirname "$LOG")"
export STUDIO_REFERENCE=1
export STUDIO_SONGS="$DATA/Songs"
export STUDIO_SETLISTS="$DATA/Setlists"
export RUST_LOG=warn
export OTEL_RESOURCE_ATTRIBUTES=host.name=voyager
version="$(defaults read "$APP/Contents/Info.plist" CFBundleShortVersionString 2>/dev/null) ($(defaults read "$APP/Contents/Info.plist" CFBundleVersion 2>/dev/null))"
echo "=== $(date) Ignition $version from $APP ===" >> "$LOG"
# Ignition's own defaults come first: --null (no track audio) --reference
# --follow-ableton 127.0.0.1 --maximized, opened on the set's Overview.
echo "Ignition $version starting. Its log: $LOG (keep this window open while it runs)"
exec "$APP/Contents/MacOS/ignition" --dmx-usb "$DMX" --setlist recital "$@" >> "$LOG" 2>&1
