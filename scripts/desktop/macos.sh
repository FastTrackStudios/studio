#!/usr/bin/env bash
# Build Studio for macOS as a Developer-ID signed, notarized, stapled .dmg:
# the installer attached to the release's GitHub Release. Ported from
# legacy's scripts/desktop/macos.sh to the rewrite's layout.
#
#   scripts/desktop/macos.sh     # -> target/desktop/Studio-<version>-macos-arm64.dmg
#
# What the bundle holds (Studio.app/Contents/MacOS):
#   studio      the app (apps/studio), its window by default; the same program
#               is the CLI and the MCP: `studio mcp`, `studio do`, `studio look`
#               (it finds the running app by its control socket). The .dmg has
#               "Install the studio command.command", which links it onto PATH.
#   clap-scan   the plug-in scan's helper, which the engine runs from beside
#               its own program (apps/studio-engine/src/parts/hosting.rs).
#
# Runs on airlock (Apple silicon), where the Developer ID identity lives in
# the build keychain and the App Store Connect API key (notarytool's) is in
# ~/.appstoreconnect/config.env. Called by the `macos` job of
# .github/workflows/release.yml; a human can run it by hand.
#
# Env (all optional):
#   VERSION     X.Y.Z (default: `release.sh version`: the stamped release
#               version, else [workspace.package]). Written into Info.plist
#               and exported to the build as FTS_RELEASE_VERSION (`studio
#               --version`), so no library recompiles for it.
#   BUILD_NO    CFBundleVersion (default: unix time)
#   OUT_DIR     where the .dmg lands (default: target/desktop)
#   PROFILE     cargo profile (default: release-fast)
#   KEYCHAIN / KEYCHAIN_PW   the build keychain (default fts-build.keychain)
#   NOTARIZE    1 (default) notarize + staple; 0 signs only (NOT distributable)
#   SIGN_ID     the signing identity (default: the keychain's Developer ID
#               Application). `-` signs ad hoc and implies NOTARIZE=0: a
#               bundle to try on a Mac without the identity, NOT distributable
#   SKIP_BUILD  1 reuses target/$PROFILE/<bin> (iterate on sign/dmg)
set -euo pipefail

title=Studio
bin=studio
helpers=(clap-scan)
category=public.app-category.music
mic="Studio plays your rigs and records your sessions: it listens to your audio interface's inputs."

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
SCRIPT_DIR="$ROOT/scripts/desktop"
icon="$SCRIPT_DIR/icon-1024.png"
VERSION="${VERSION:-$(bash scripts/release.sh version)}"
[[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "version '$VERSION' is not X.Y.Z" >&2; exit 2; }
export FTS_RELEASE_VERSION="$VERSION"
BUILD_NO="${BUILD_NO:-$(date +%s)}"
OUT_DIR="${OUT_DIR:-$ROOT/target/desktop}"
PROFILE="${PROFILE:-release-fast}"
NOTARIZE="${NOTARIZE:-1}"
BUNDLE_ID="app.fasttrackstudio.studio.mac"
mkdir -p "$OUT_DIR"

command -v devenv >/dev/null || { echo "no devenv on this host" >&2; exit 1; }

# ── The Developer ID identity ───────────────────────────────────────────────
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
echo "=== $title $VERSION (build $BUILD_NO): signing identity: $SIGN_ID ==="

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
HELPER_BINS=()
for h in "${helpers[@]}"; do HELPER_BINS+=("$TARGET/$PROFILE/$h"); done
if [ "${SKIP_BUILD:-}" = 1 ]; then
    echo "=== SKIP_BUILD=1: reusing $BIN ${HELPER_BINS[*]} ==="
else
    # zlib from the macOS SDK, not the dev shell's (macos-libs.sh).
    libs="$(bash "$SCRIPT_DIR/macos-libs.sh" config)"
    # Two invocations, as `just helpers` and `just studio` build them: the
    # helper's features never unify into the app's.
    echo "=== cargo build --profile $PROFILE: clap-scan, then studio (--config $libs) ==="
    devenv shell -- cargo build --profile "$PROFILE" -p clap-host --bin clap-scan --config "$libs"
    devenv shell -- cargo build --profile "$PROFILE" -p studio --bin studio --config "$libs"
fi
for b in "$BIN" "${HELPER_BINS[@]}"; do
    [ -x "$b" ] || { echo "ERROR: the build produced no $b" >&2; exit 1; }
    file -b "$b" | grep -q 'Mach-O 64-bit executable arm64' \
        || { echo "ERROR: $b is not an arm64 Mach-O: $(file -b "$b")" >&2; exit 1; }
done
got="$(OTEL_SDK_DISABLED=true "$BIN" --version)"
[ "$got" = "studio $VERSION" ] || { echo "ERROR: $BIN --version says '$got', not 'studio $VERSION'" >&2; exit 1; }

# ── The bundle ──────────────────────────────────────────────────────────────
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
APP="$STAGE/$title.app"
MACOS="$APP/Contents/MacOS"
mkdir -p "$MACOS" "$APP/Contents/Resources"
cp "$BIN" "$MACOS/$bin"
for b in "${HELPER_BINS[@]}"; do cp "$b" "$MACOS/"; done
chmod +x "$MACOS"/*

# Only what every Mac has: nothing from /nix/store.
for b in "$bin" "${helpers[@]}"; do bash "$SCRIPT_DIR/macos-libs.sh" guard "$MACOS/$b"; done

if [ -f "$icon" ]; then
    iconset="$STAGE/$title.iconset"
    mkdir -p "$iconset"
    for s in 16 32 128 256 512; do
        sips -z "$s" "$s" "$icon" --out "$iconset/icon_${s}x${s}.png" >/dev/null
        sips -z $((s * 2)) $((s * 2)) "$icon" --out "$iconset/icon_${s}x${s}@2x.png" >/dev/null
    done
    iconutil -c icns "$iconset" -o "$APP/Contents/Resources/$title.icns"
fi

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>$title</string>
    <key>CFBundleDisplayName</key><string>$title</string>
    <key>CFBundleIdentifier</key><string>$BUNDLE_ID</string>
    <key>CFBundleExecutable</key><string>$bin</string>
    <key>CFBundleIconFile</key><string>$title</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$VERSION</string>
    <key>CFBundleVersion</key><string>$BUILD_NO</string>
    <key>LSMinimumSystemVersion</key><string>13.0</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>LSApplicationCategoryType</key><string>$category</string>
    <key>NSMicrophoneUsageDescription</key><string>$mic</string>
    <key>NSBluetoothAlwaysUsageDescription</key><string>$title listens to Bluetooth MIDI footswitches and controllers.</string>
</dict>
</plist>
PLIST
plutil -lint "$APP/Contents/Info.plist" >/dev/null

# ── Sign (hardened runtime: notarization requires it) ───────────────────────
ENT="$SCRIPT_DIR/macos.entitlements"
plutil -lint "$ENT" >/dev/null
echo "=== signing ($SIGN_ID, hardened runtime) ==="
# The helper loads plug-ins too: the app's entitlements, inside out.
for h in "${helpers[@]}"; do
    codesign --force ${SIGN_FLAGS[@]+"${SIGN_FLAGS[@]}"} --options runtime \
        --entitlements "$ENT" --sign "$SIGN_ID" "$MACOS/$h"
done
codesign --force ${SIGN_FLAGS[@]+"${SIGN_FLAGS[@]}"} --options runtime \
    --entitlements "$ENT" --sign "$SIGN_ID" "$APP"
codesign --verify --deep --strict --verbose=2 "$APP"

# ── The disk image ──────────────────────────────────────────────────────────
DMG="$OUT_DIR/$title-$VERSION-macos-arm64.dmg"
DMGROOT="$STAGE/dmg"
mkdir -p "$DMGROOT"
cp -R "$APP" "$DMGROOT/"
ln -s /Applications "$DMGROOT/Applications"
# The CLI and MCP: the app's own program, linked onto PATH.
cat > "$DMGROOT/Install the studio command.command" <<'SH'
#!/bin/sh
# Links Studio's program onto PATH as `studio` (the CLI: `studio mcp` for an
# agent, `studio do`, `studio look`). Drag Studio to Applications first.
set -e
app=/Applications/Studio.app/Contents/MacOS/studio
[ -x "$app" ] || { echo "Drag Studio into Applications first, then run this again."; exit 1; }
dir=/usr/local/bin
mkdir -p "$dir" 2>/dev/null || sudo mkdir -p "$dir"
ln -sf "$app" "$dir/studio" 2>/dev/null || sudo ln -sf "$app" "$dir/studio"
echo "studio is $dir/studio: $("$dir/studio" --version)"
echo 'An agent connects with: studio mcp'
SH
chmod +x "$DMGROOT/Install the studio command.command"
rm -f "$DMG"
hdiutil create -volname "$title $VERSION" -srcfolder "$DMGROOT" -ov -format UDZO "$DMG" >/dev/null
codesign --force ${SIGN_FLAGS[@]+"${SIGN_FLAGS[@]}"} --sign "$SIGN_ID" "$DMG"

if [ "$NOTARIZE" != 1 ]; then
    echo "=== NOTARIZE=0: signed only, NOT distributable: $DMG ==="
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

spctl -a -vv -t open --context context:primary-signature "$DMG"
MOUNT="$STAGE/mnt"
mkdir -p "$MOUNT"
hdiutil attach "$DMG" -nobrowse -readonly -mountpoint "$MOUNT" >/dev/null
trap 'hdiutil detach "$MOUNT" >/dev/null 2>&1 || true; rm -rf "$STAGE"' EXIT
spctl -a -vv -t exec "$MOUNT/$title.app" \
    || { echo "ERROR: Gatekeeper refused the app inside the image" >&2; exit 1; }
OTEL_SDK_DISABLED=true "$MOUNT/$title.app/Contents/MacOS/$bin" --version

echo "=== done: $DMG ($(du -h "$DMG" | cut -f1)) ==="
echo "dmg=$DMG"
