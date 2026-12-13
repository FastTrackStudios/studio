#!/usr/bin/env bash
# Studio-Connect-Ableton.dmg: the Ableton connector as a double-clickable
# installer for a friend's Mac, signed with the Developer ID, notarized and
# stapled (no Gatekeeper steps for whoever opens it).
#
#   just studio-connect-ableton-dmg     # builds the universal program, then this
#   scripts/desktop/studio-connect-ableton-dmg.sh   # -> target/studio-connect-ableton/Studio-Connect-Ableton.dmg
#
# On airlock, one macOS bundle at a time: take studio-bundle's lock (lockf on
# <studio-build>/target/.build.lock) around it, in the persistent checkout at
# the pushed commit; see docs/apps.md or apps/studio-connect-ableton/README.md.
#
# "Install Studio Link.app" is an AppleScript applet (osacompile, Apple's own
# signed-able stub, so it never opens Terminal): it runs the program beside it
# (Contents/MacOS/studio-connect-ableton --no-pause), then shows what it did
# and the next steps in a dialog. Beside it in the image, "Read me.txt".
#
# Env: KEYCHAIN (fts-build.keychain), KEYCHAIN_PW (fts-build), SIGN=0 to
# build unsigned (the keychain unavailable), NOTARIZE=0 to sign only.
# Notarization uses the App Store Connect key in ~/.appstoreconnect/config.env.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT="$ROOT/target/studio-connect-ableton"
BIN="$OUT/studio-connect-ableton"
APPNAME="Install Studio Link"
DMG="$OUT/Studio-Connect-Ableton.dmg"
KEYCHAIN="${KEYCHAIN:-fts-build.keychain}"
KEYCHAIN_PW="${KEYCHAIN_PW:-fts-build}"
SIGN="${SIGN:-1}"
NOTARIZE="${NOTARIZE:-1}"
[ -x "$BIN" ] || { echo "no $BIN: run \`just studio-connect-ableton-mac\` first" >&2; exit 1; }

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
APP="$STAGE/$APPNAME.app"

cat > "$STAGE/install.applescript" <<'APPLESCRIPT'
set here to POSIX path of (path to me)
set program to here & "Contents/MacOS/studio-connect-ableton"
try
    set said to do shell script quoted form of program & " --no-pause 2>&1"
    set ok to true
on error message
    set said to message
    set ok to false
end try
set nextSteps to "Next:" & return & ¬
    "1. Quit Ableton Live and open it again." & return & ¬
    "2. Live > Settings > Link, Tempo & MIDI: in a free Control Surface slot choose \"Studio Link\" (Input and Output: None)." & return & ¬
    "3. Send your IP address (System Settings > Wi-Fi > Details…) to the person running Studio." & return & ¬
    "If your firewall asks whether Live may accept incoming connections, click Allow."
if ok then
    display dialog "Studio Link is installed." & return & return & said & return & return & nextSteps buttons {"Done"} default button "Done" with title "Studio Link for Ableton" with icon note
else
    display dialog "Studio Link couldn't be installed:" & return & return & said & return & return & "See \"Read me.txt\" for the manual way." buttons {"Done"} default button "Done" with title "Studio Link for Ableton" with icon caution
end if
APPLESCRIPT
osacompile -o "$APP" "$STAGE/install.applescript"
cp "$BIN" "$APP/Contents/MacOS/studio-connect-ableton"
chmod +x "$APP/Contents/MacOS/studio-connect-ableton"
plutil -replace CFBundleIdentifier -string app.fasttrackstudio.studio-link-installer "$APP/Contents/Info.plist"
plutil -replace CFBundleName -string "$APPNAME" "$APP/Contents/Info.plist"
plutil -replace CFBundleShortVersionString -string "1.0" "$APP/Contents/Info.plist"
# The FTS icon in place of the applet's.
icon="$ROOT/scripts/desktop/icon-1024.png"
if [ -f "$icon" ] && [ -f "$APP/Contents/Resources/applet.icns" ]; then
    mkdir -p "$STAGE/icon.iconset"
    for s in 16 32 128 256 512; do
        sips -z "$s" "$s" "$icon" --out "$STAGE/icon.iconset/icon_${s}x${s}.png" >/dev/null
        sips -z $((s * 2)) $((s * 2)) "$icon" --out "$STAGE/icon.iconset/icon_${s}x${s}@2x.png" >/dev/null
    done
    iconutil -c icns "$STAGE/icon.iconset" -o "$APP/Contents/Resources/applet.icns"
fi
xattr -cr "$APP"

# How to install, beside it.
mkdir -p "$STAGE/dmg"
cat > "$STAGE/dmg/Read me.txt" <<'TEXT'
Studio Link for Ableton: let Studio (on another computer) follow your Live set.
You need Ableton Live 11 or later, and both computers on the same network.

1. Double-click "Install Studio Link". It puts Studio Link into every
   Ableton Live User Library on this Mac and says where.
2. Quit Live and open it again (Live only finds new scripts when it starts).
3. Live > Settings > Link, Tempo & MIDI: in a free Control Surface slot
   choose "Studio Link". Leave its Input and Output set to None.
4. Send this computer's IP address to the person running Studio:
   System Settings > Wi-Fi (or Network) > Details… next to your network.
   If your firewall asks whether Live may accept incoming network
   connections, click Allow. Studio Link listens on UDP port 9001, or the
   first free of 47201-47203 if something else has it (Live shows which in
   its status bar and Log.txt); Studio finds it on whichever it took.

The manual way (if the installer can't): copy the "Studio_Link" folder into
  ~/Music/Ableton/User Library/Remote Scripts/
(make "Remote Scripts" if it isn't there), then do steps 2 to 4.
To remove it: delete that Studio_Link folder and restart Live.
TEXT
cp -R "$ROOT/features/session/transport-link/midi-sync/ableton/Studio_Link" "$STAGE/dmg/Studio_Link"
find "$STAGE/dmg/Studio_Link" -name '__pycache__' -prune -exec rm -rf {} +

if [ "$SIGN" = 1 ]; then
    timeout 30 security unlock-keychain -p "$KEYCHAIN_PW" "$KEYCHAIN" || { echo "the keychain didn't unlock (hung?)" >&2; exit 1; }
    SIGN_ID="$(timeout 30 security find-identity -v -p codesigning "$KEYCHAIN" | awk -F'"' '/Developer ID Application/ {print $2; exit}')"
    [ -n "$SIGN_ID" ] || { echo "no Developer ID Application identity in $KEYCHAIN" >&2; exit 1; }
    echo "=== signing with $SIGN_ID ==="
    codesign --force --keychain "$KEYCHAIN" --timestamp --options runtime --sign "$SIGN_ID" "$APP/Contents/MacOS/studio-connect-ableton"
    codesign --force --keychain "$KEYCHAIN" --timestamp --options runtime --sign "$SIGN_ID" "$APP"
    codesign --verify --deep --strict --verbose=2 "$APP"
fi
cp -R "$APP" "$STAGE/dmg/"
rm -f "$DMG"
hdiutil create -volname "Studio Connect Ableton" -srcfolder "$STAGE/dmg" -ov -format UDZO "$DMG" >/dev/null
if [ "$SIGN" != 1 ]; then
    echo "=== SIGN=0: unsigned: $DMG ==="
    exit 0
fi
codesign --force --keychain "$KEYCHAIN" --timestamp --sign "$SIGN_ID" "$DMG"
if [ "$NOTARIZE" = 1 ]; then
    # shellcheck disable=SC1091
    source "$HOME/.appstoreconnect/config.env"
    xcrun notarytool submit "$DMG" --key "$ASC_KEY_PATH" --key-id "$ASC_KEY_ID" --issuer "$ASC_ISSUER_ID" --wait | tee "$STAGE/notary.log"
    grep -q 'status: Accepted' "$STAGE/notary.log" || { echo "notarization not Accepted" >&2; exit 1; }
    xcrun stapler staple "$DMG"
fi
echo "=== Gatekeeper ==="
spctl -a -vv -t install "$DMG"
xcrun stapler validate "$DMG"
MNT="$STAGE/mnt"; mkdir -p "$MNT"
hdiutil attach "$DMG" -nobrowse -readonly -mountpoint "$MNT" >/dev/null
spctl -a -vv -t exec "$MNT/$APPNAME.app"
hdiutil detach "$MNT" >/dev/null
echo "dmg=$DMG"
shasum -a 256 "$DMG"
