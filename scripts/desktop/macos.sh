#!/usr/bin/env bash
# Build Studio (apps/studio, the `studio` program) for macOS as a
# Developer-ID signed, notarized, stapled .dmg: legacy's
# scripts/desktop/macos.sh (origin/legacy), for the rewrite.
#
#   scripts/desktop/macos.sh   # -> target/desktop/<Title>-<version>-macos-arm64.dmg (and .zip of the .app)
#
# Runs on airlock (Apple silicon): the Developer ID identity is in the build
# keychain (fts-build.keychain) and the App Store Connect API key notarytool
# uses is in ~/.appstoreconnect/config.env. Nothing comes from GitHub secrets.
#
# What ships: one program. The rewrite's `studio` is the window, the engine
# (in process), the CLI (`studio do`, `studio look`, `studio script`) and the
# MCP (`studio mcp`). Beside it, `clap-scan`, the plug-in scan's helper,
# which the engine runs from beside its own program
# (apps/studio-engine/src/parts/hosting.rs). The .dmg also holds
# "Install the studio command.command", which links `studio` onto PATH. Old Studio shipped `studio-mcp` as a program of its own;
# here it is a link to `studio` beside it (Contents/MacOS/studio-mcp), which
# `studio` answers as `studio mcp`. For the CLI on PATH:
#   ln -s "/Applications/<Title>.app/Contents/MacOS/studio" ~/.local/bin/studio
#
# Env (all optional):
#   VERSION     X.Y.Z for Info.plist and the file name (default:
#               `release.sh version`: the stamped release version, else the
#               root manifest's). Exported to the build as FTS_RELEASE_VERSION,
#               which only the `studio` binary reads (`studio --version`).
#   BUILD_NO    CFBundleVersion (default: unix time)
#   TITLE       the app's name (default "Studio Rewrite", so it installs
#               beside old Studio's Studio.app; "Studio" once it replaces it)
#   BUNDLE_ID   (default app.fasttrackstudio.studio.rewrite, or
#               app.fasttrackstudio.studio.mac with TITLE=Studio)
#   OUT_DIR     where the .dmg lands (default target/desktop)
#   PROFILE     cargo profile (default release-fast: the justfile's release
#               build, so airlock's kache store and target/ stay warm)
#   KEYCHAIN / KEYCHAIN_PW   the build keychain (default fts-build.keychain;
#               unlocked only when KEYCHAIN_PW is set)
#   NOTARIZE    1 (default) notarize + staple; 0 signs only (NOT distributable)
#   SIGN_ID     the signing identity (default: the keychain's Developer ID
#               Application). `-` signs ad hoc and implies NOTARIZE=0
#   SKIP_BUILD  1 reuses target/$PROFILE/studio
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
SCRIPT_DIR="$ROOT/scripts/desktop"

bin=studio
mcp_link=studio-mcp
TITLE="${TITLE:-Studio Rewrite}"
if [ "$TITLE" = Studio ]; then default_id=app.fasttrackstudio.studio.mac; else default_id=app.fasttrackstudio.studio.rewrite; fi
BUNDLE_ID="${BUNDLE_ID:-$default_id}"
icon="$SCRIPT_DIR/icon-1024.png"
category=public.app-category.music
mic="Studio plays your rigs and records your sessions: it listens to your audio interface's inputs."

VERSION="${VERSION:-$(bash scripts/release.sh version)}"
[[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "version '$VERSION' is not X.Y.Z" >&2; exit 2; }
export FTS_RELEASE_VERSION="$VERSION"
BUILD_NO="${BUILD_NO:-$(date +%s)}"
OUT_DIR="${OUT_DIR:-$ROOT/target/desktop}"
PROFILE="${PROFILE:-release-fast}"
NOTARIZE="${NOTARIZE:-1}"
mkdir -p "$OUT_DIR"

# ── The signing identity ────────────────────────────────────────────────────
KEYCHAIN="${KEYCHAIN:-fts-build.keychain}"
if [ "${SIGN_ID:-}" = - ]; then
    NOTARIZE=0
    SIGN_FLAGS=()
else
    SIGN_FLAGS=(--keychain "$KEYCHAIN" --timestamp)
    if [ -n "${KEYCHAIN_PW:-}" ]; then security unlock-keychain -p "$KEYCHAIN_PW" "$KEYCHAIN"; fi
fi
SIGN_ID="${SIGN_ID:-$(security find-identity -v -p codesigning "$KEYCHAIN" \
    | awk -F'"' '/Developer ID Application/ {print $2; exit}')}"
if [ -z "$SIGN_ID" ]; then
    echo "ERROR: no \"Developer ID Application\" identity in $KEYCHAIN." >&2
    exit 1
fi
echo "=== $TITLE $VERSION (build $BUILD_NO, $BUNDLE_ID): signing identity: $SIGN_ID ==="

if [ "$NOTARIZE" = 1 ]; then
    # shellcheck disable=SC1090,SC1091
    [ -f "$HOME/.appstoreconnect/config.env" ] && source "$HOME/.appstoreconnect/config.env"
    : "${ASC_KEY_ID:?ASC_KEY_ID missing (~/.appstoreconnect/config.env): needed to notarize}"
    : "${ASC_ISSUER_ID:?ASC_ISSUER_ID missing: needed to notarize}"
    : "${ASC_KEY_PATH:?ASC_KEY_PATH missing: needed to notarize}"
fi

# ── Build ───────────────────────────────────────────────────────────────────
TARGET="${CARGO_TARGET_DIR:-$ROOT/target}"
BIN="$TARGET/$PROFILE/$bin"
HELPER="$TARGET/$PROFILE/clap-scan"
if [ "${SKIP_BUILD:-}" = 1 ]; then
    echo "=== SKIP_BUILD=1: reusing $BIN and $HELPER ==="
else
    command -v devenv >/dev/null || { echo "no devenv on this host" >&2; exit 1; }
    # zlib from the macOS SDK, not the dev shell's (macos-libs.sh).
    libs="$(bash "$SCRIPT_DIR/macos-libs.sh" config)"
    # The helper on its own, as `just helpers` builds it: its features never
    # unify into the app's.
    echo "=== cargo build --profile $PROFILE: clap-scan, then studio (--config $libs) ==="
    devenv shell -- cargo build --profile "$PROFILE" -p clap-host --bin clap-scan --config "$libs"
    devenv shell -- cargo build --profile "$PROFILE" -p studio --config "$libs"
fi
for b in "$BIN" "$HELPER"; do
    [ -x "$b" ] || { echo "ERROR: the build produced no $b" >&2; exit 1; }
    file -b "$b" | grep -q 'Mach-O 64-bit executable arm64' \
        || { echo "ERROR: $b is not an arm64 Mach-O: $(file -b "$b")" >&2; exit 1; }
done
got="$(OTEL_SDK_DISABLED=true "$BIN" --version)"
[ "$got" = "studio $VERSION" ] || { echo "ERROR: $BIN --version says '$got', not 'studio $VERSION'" >&2; exit 1; }

# ── The bundle ──────────────────────────────────────────────────────────────
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
APP="$STAGE/$TITLE.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/$bin"
cp "$HELPER" "$APP/Contents/MacOS/clap-scan"
chmod +x "$APP/Contents/MacOS/$bin" "$APP/Contents/MacOS/clap-scan"
ln -s "$bin" "$APP/Contents/MacOS/$mcp_link"

# Only what every Mac has: nothing from /nix/store.
bash "$SCRIPT_DIR/macos-libs.sh" guard "$APP/Contents/MacOS/$bin"
bash "$SCRIPT_DIR/macos-libs.sh" guard "$APP/Contents/MacOS/clap-scan"

iconset="$STAGE/$TITLE.iconset"
mkdir -p "$iconset"
for s in 16 32 128 256 512; do
    sips -z "$s" "$s" "$icon" --out "$iconset/icon_${s}x${s}.png" >/dev/null
    sips -z $((s * 2)) $((s * 2)) "$icon" --out "$iconset/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$APP/Contents/Resources/$TITLE.icns"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>$TITLE</string>
    <key>CFBundleDisplayName</key><string>$TITLE</string>
    <key>CFBundleIdentifier</key><string>$BUNDLE_ID</string>
    <key>CFBundleExecutable</key><string>$bin</string>
    <key>CFBundleIconFile</key><string>$TITLE</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$VERSION</string>
    <key>CFBundleVersion</key><string>$BUILD_NO</string>
    <key>LSMinimumSystemVersion</key><string>13.0</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>LSApplicationCategoryType</key><string>$category</string>
    <key>NSMicrophoneUsageDescription</key><string>$mic</string>
    <key>NSBluetoothAlwaysUsageDescription</key><string>$TITLE listens to Bluetooth MIDI footswitches and controllers.</string>
    <key>NSLocalNetworkUsageDescription</key><string>$TITLE sends the lighting as sACN to consoles and viewers on your network.</string>
</dict>
</plist>
PLIST
plutil -lint "$APP/Contents/Info.plist" >/dev/null

# ── Sign (hardened runtime: notarization requires it) ───────────────────────
ENT="$SCRIPT_DIR/macos.entitlements"
plutil -lint "$ENT" >/dev/null
echo "=== signing ($SIGN_ID, hardened runtime) ==="
# The helper loads plug-ins too: the app's entitlements, inside out.
codesign --force ${SIGN_FLAGS[@]+"${SIGN_FLAGS[@]}"} --options runtime \
    --entitlements "$ENT" --sign "$SIGN_ID" "$APP/Contents/MacOS/clap-scan"
codesign --force ${SIGN_FLAGS[@]+"${SIGN_FLAGS[@]}"} --options runtime \
    --entitlements "$ENT" --sign "$SIGN_ID" "$APP"
codesign --verify --deep --strict --verbose=2 "$APP"

# ── The disk image, and the .app zipped ─────────────────────────────────────
DMG="$OUT_DIR/${TITLE// /-}-$VERSION-macos-arm64.dmg"
ZIP="$OUT_DIR/${TITLE// /-}-$VERSION-macos-arm64.zip"
DMGROOT="$STAGE/dmg"
mkdir -p "$DMGROOT"
cp -R "$APP" "$DMGROOT/"
ln -s /Applications "$DMGROOT/Applications"
# The CLI and MCP: the app's own program, linked onto PATH.
cat > "$DMGROOT/Install the studio command.command" <<SH
#!/bin/sh
# Links Studio's program onto PATH as \`studio\` (the CLI: \`studio mcp\` for an
# agent, \`studio do\`, \`studio look\`). Drag $TITLE into Applications first.
set -e
app="/Applications/$TITLE.app/Contents/MacOS/studio"
[ -x "\$app" ] || { echo "Drag $TITLE into Applications first, then run this again."; exit 1; }
dir=/usr/local/bin
mkdir -p "\$dir" 2>/dev/null || sudo mkdir -p "\$dir"
ln -sf "\$app" "\$dir/studio" 2>/dev/null || sudo ln -sf "\$app" "\$dir/studio"
echo "studio is \$dir/studio: \$(OTEL_SDK_DISABLED=true "\$dir/studio" --version)"
echo 'An agent connects with: studio mcp'
SH
chmod +x "$DMGROOT/Install the studio command.command"
rm -f "$DMG" "$ZIP"
hdiutil create -volname "$TITLE $VERSION" -srcfolder "$DMGROOT" -ov -format UDZO "$DMG" >/dev/null
codesign --force ${SIGN_FLAGS[@]+"${SIGN_FLAGS[@]}"} --sign "$SIGN_ID" "$DMG"

zip_app() { (cd "$(dirname "$1")" && ditto -c -k --keepParent "$(basename "$1")" "$ZIP"); }

if [ "$NOTARIZE" != 1 ]; then
    zip_app "$APP"
    echo "=== NOTARIZE=0: signed only, NOT distributable: $DMG, $ZIP ==="
    echo "dmg=$DMG"
    exit 0
fi

# ── Notarize + staple ───────────────────────────────────────────────────────
echo "=== notarizing $DMG (waits for Apple) ==="
xcrun notarytool submit "$DMG" \
    --key "$ASC_KEY_PATH" --key-id "$ASC_KEY_ID" --issuer "$ASC_ISSUER_ID" --wait \
    | tee "$STAGE/notary.log"
grep -q 'status: Accepted' "$STAGE/notary.log" \
    || { echo "ERROR: notarization was not Accepted (see the log above)" >&2; exit 1; }
xcrun stapler staple "$DMG"
xcrun stapler validate "$DMG"
# The .app's ticket is the image's (Apple notarized what is inside it), so
# staple it too and zip the stapled .app.
xcrun stapler staple "$APP" || true
zip_app "$APP"

spctl -a -vv -t open --context context:primary-signature "$DMG"
MOUNT="$STAGE/mnt"
mkdir -p "$MOUNT"
hdiutil attach "$DMG" -nobrowse -readonly -mountpoint "$MOUNT" >/dev/null
trap 'hdiutil detach "$MOUNT" >/dev/null 2>&1 || true; rm -rf "$STAGE"' EXIT
spctl -a -vv -t exec "$MOUNT/$TITLE.app" \
    || { echo "ERROR: Gatekeeper refused the app inside the image" >&2; exit 1; }
OTEL_SDK_DISABLED=true "$MOUNT/$TITLE.app/Contents/MacOS/$bin" --version

echo "=== done: $DMG ($(du -h "$DMG" | cut -f1)), $ZIP ($(du -h "$ZIP" | cut -f1)) ==="
echo "dmg=$DMG"
echo "zip=$ZIP"
