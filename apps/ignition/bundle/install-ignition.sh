#!/bin/bash
# Install the Ignition staged beside this file (studio-builds/ignition-<commit>/)
# as /Applications/Ignition.app, and its launcher on the Desktop. Shipped
# beside the app by scripts/bundle/macos.sh (APP=ignition);
# docs/ignition/show-day.md, "Install".
#
# - Checks the staged files' checksums (SHA256SUMS) and Gatekeeper first:
#   nothing is changed if either fails.
# - Refuses while Ignition runs (quit it first).
# - Keeps the previous app: /Applications/Ignition.app is moved to
#   /Applications/Ignition (previous).app (an older "previous" is removed),
#   and the Desktop's launcher to "Ignition Recital.command.previous".
# - Never touches /Applications/Studio.app, Studio, Live or the songs.
#
# Back to the previous one:
#   rm -rf /Applications/Ignition.app
#   mv "/Applications/Ignition (previous).app" /Applications/Ignition.app
#   mv ~/Desktop/"Ignition Recital.command.previous" ~/Desktop/"Ignition Recital.command"
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
APPS=/Applications
NEW="$APPS/Ignition.app"
OLD="$APPS/Ignition (previous).app"
DESK="$HOME/Desktop/Ignition Recital.command"
stop() { echo "install-ignition: $1" >&2; exit 1; }

zip="$(ls "$here"/Ignition-*-macos-arm64.zip 2>/dev/null | head -1)"
[ -n "$zip" ] || stop "no Ignition-*-macos-arm64.zip beside this script"
[ -f "$here/Ignition Recital.command" ] || stop "no 'Ignition Recital.command' beside this script"
[ -f "$here/COMMIT" ] && echo "commit: $(cat "$here/COMMIT")"
if [ -f "$here/SHA256SUMS" ]; then
    (cd "$here" && shasum -a 256 -c SHA256SUMS) || stop "checksums don't match: copy the build again"
else
    echo "WARNING: no SHA256SUMS to check against"
fi
pgrep -f '/Ignition.app/Contents/MacOS/ignition( --|$)' >/dev/null && stop "Ignition is running: quit it first"

# Unpacked and checked aside, so a bad zip changes nothing.
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
ditto -x -k "$zip" "$work"
[ -x "$work/Ignition.app/Contents/MacOS/ignition" ] || stop "the zip holds no Ignition.app"
spctl -a -vv -t exec "$work/Ignition.app" || stop "Gatekeeper refuses the staged app"
version="$(defaults read "$work/Ignition.app/Contents/Info.plist" CFBundleShortVersionString) ($(defaults read "$work/Ignition.app/Contents/Info.plist" CFBundleVersion))"

if [ -d "$NEW" ]; then
    was="$(defaults read "$NEW/Contents/Info.plist" CFBundleVersion 2>/dev/null || echo '?')"
    rm -rf "$OLD"
    mv "$NEW" "$OLD"
    echo "previous Ignition (build $was) kept at $OLD"
fi
ditto "$work/Ignition.app" "$NEW"
spctl -a -vv -t exec "$NEW"

if [ -f "$DESK" ]; then
    mv -f "$DESK" "$DESK.previous"
    echo "previous launcher kept at $DESK.previous"
fi
cp "$here/Ignition Recital.command" "$DESK"
chmod +x "$DESK"
echo "installed Ignition $version at $NEW; launcher at $DESK"
