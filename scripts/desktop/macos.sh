#!/usr/bin/env bash
# Build Studio (apps/studio, the `Studio` program) for macOS
# as a Developer-ID signed, notarized, stapled .dmg: the installer attached
# to the release's GitHub Release, and what scripts/install.sh installs.
#
#   scripts/desktop/macos.sh     # -> target/desktop/Studio-<version>-macos-arm64.dmg
#
# Runs on airlock (Apple silicon), where the Developer ID identity lives in
# the dedicated build keychain and the App Store Connect API key (the same
# one TestFlight uses) is in ~/.appstoreconnect/config.env, which notarytool
# reads. Nothing is read from GitHub secrets. Called by the `macos` job of
# .github/workflows/desktop.yml; a human can run it by hand.
#
# Env (all optional):
#   VERSION     X.Y.Z, the release's version (default: `release.sh version`:
#               the stamped release version, else [workspace.package]).
#               Written into Info.plist here and exported to the build as
#               FTS_RELEASE_VERSION (fts-version: the app's own version),
#               so no workspace crate recompiles for it.
#   BUILD_NO    CFBundleVersion (default: unix time)
#   OUT_DIR     where the .dmg lands (default: target/desktop)
#   PROFILE     cargo profile (default: release-fast, what the iOS build uses,
#               so airlock's target/ stays warm)
#   KEYCHAIN / KEYCHAIN_PW   the build keychain (default fts-build.keychain,
#               password unlocked only when KEYCHAIN_PW is set)
#   NOTARIZE    1 (default) notarize + staple; 0 signs only (a local test: the
#               result is NOT distributable)
#   SIGN_ID     the signing identity (default: the keychain's Developer ID
#               Application). `-` signs ad hoc, with no keychain or
#               timestamp, and implies NOTARIZE=0: a bundle to test on a Mac
#               without the Developer ID (voyager), NOT distributable
#   SKIP_BUILD  1 reuses target/$PROFILE/<bin> (iterate on sign/dmg)
#
# arm64 only for now (airlock is Apple silicon; x86_64-apple-darwin is in the
# toolchain, so a universal build is a lipo away). Ships what is in the
# build: Studio inlines its styles and assets (no dioxus `asset!()`), so the
# Mach-O is the whole app, and it is the bundle's executable — no launcher
# script, which is not a thing to hand a notary. Without `embed-web`: the
# browser remote's wasm build does not run on macOS yet (deploy-macos.sh).
set -euo pipefail

app=studio
# Studio is apps/studio (the cargo package `studio-app`, its program
# `Studio`), drawn by Blitz (`--features native`), with its engine beside
# it in Contents/MacOS: `daw-extension`, which the app finds next to its own
# program (apps/studio/docs/development.md, "The engine"). Beside them, Signal's
# rig engine (`rig-extension`, the Rig window's) and its headphone mixer
# (`signal-phones`, which the rig starts from beside its own program). And
# `studio-mcp`, Studio's MCP for an agent (crates/studio-connect/mcp), which
# finds the running app by its control socket: an agent runs
# Studio.app/Contents/MacOS/studio-mcp.
crate=studio-app; built=Studio; bin=Studio; title=Studio
engine_crate=daw-extension; engine_bin=daw-extension
rig_crates=(-p rig-extension -p guitar); rig_bins=(rig-extension signal-phones)
mcp_crate=studio-mcp; mcp_bin=studio-mcp
features="--no-default-features --features native"
# TODO(monorepo): Studio's own icon, in apps/studio, once it has one.
icon=crates/studio-engine/engine/engine-host/ios/Assets.xcassets/AppIcon.appiconset/icon-1024.png
category=public.app-category.music
mic="Studio plays your rigs and records your sessions: it listens to your audio interface's inputs."

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
SCRIPT_DIR="$ROOT/scripts/desktop"
VERSION="${VERSION:-$(bash scripts/release.sh version)}"
[[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "version '$VERSION' is not X.Y.Z" >&2; exit 2; }
export FTS_RELEASE_VERSION="$VERSION"
BUILD_NO="${BUILD_NO:-$(date +%s)}"
OUT_DIR="${OUT_DIR:-$ROOT/target/desktop}"
PROFILE="${PROFILE:-release-fast}"
NOTARIZE="${NOTARIZE:-1}"
BUNDLE_ID="app.fasttrackstudio.$app.mac"
mkdir -p "$OUT_DIR"

# ── Tools ───────────────────────────────────────────────────────────────────
command -v devenv >/dev/null || { echo "no devenv on this host" >&2; exit 1; }

# ── The Developer ID identity ───────────────────────────────────────────────
KEYCHAIN="${KEYCHAIN:-fts-build.keychain}"
if [ "${SIGN_ID:-}" = - ]; then
    NOTARIZE=0
    # codesign's own flags for ad hoc: no keychain, no timestamp server.
    SIGN_FLAGS=()
else
    SIGN_FLAGS=(--keychain "$KEYCHAIN" --timestamp)
    if [ -n "${KEYCHAIN_PW:-}" ]; then security unlock-keychain -p "$KEYCHAIN_PW" "$KEYCHAIN"; fi
fi
SIGN_ID="${SIGN_ID:-$(security find-identity -v -p codesigning "$KEYCHAIN" \
    | awk -F'"' '/Developer ID Application/ {print $2; exit}')}"
if [ -z "$SIGN_ID" ]; then
    echo "ERROR: no \"Developer ID Application\" identity in $KEYCHAIN." >&2
    echo "       The App Store identities cannot sign a directly distributed .dmg;" >&2
    echo "       the Captain has to issue and import one (developer.apple.com)." >&2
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
BIN="$ROOT/target/$PROFILE/$built"
ENGINE="$ROOT/target/$PROFILE/$engine_bin"
RIG_BINS=()
for b in "${rig_bins[@]}"; do RIG_BINS+=("$ROOT/target/$PROFILE/$b"); done
MCP="$ROOT/target/$PROFILE/$mcp_bin"
if [ "${SKIP_BUILD:-}" = 1 ]; then
    echo "=== SKIP_BUILD=1: reusing $BIN, $ENGINE, ${RIG_BINS[*]} and $MCP ==="
else
    # zlib from the macOS SDK, not the dev shell's (macos-libs.sh).
    libs="$(bash "$SCRIPT_DIR/macos-libs.sh" config)"
    # Four builds: the app's --no-default-features is not the engine's, and
    # the rig's own invocation keeps cargo from unifying its features into
    # the engine's (the Justfile's _rig-build, the same set); the MCP
    # shares nothing with them.
    echo "=== cargo build --profile $PROFILE -p $engine_crate; ${rig_crates[*]}; -p $mcp_crate; -p $crate $features (--config $libs) ==="
    devenv shell -- cargo build --profile "$PROFILE" -p "$engine_crate" --config "$libs"
    devenv shell -- cargo build --profile "$PROFILE" "${rig_crates[@]}" "${rig_bins[@]/#/--bin=}" --config "$libs"
    devenv shell -- cargo build --profile "$PROFILE" -p "$mcp_crate" --config "$libs"
    # shellcheck disable=SC2086
    devenv shell -- cargo build --profile "$PROFILE" -p "$crate" $features --config "$libs"
fi
for built_bin in "$BIN" "$ENGINE" "${RIG_BINS[@]}" "$MCP"; do
    [ -x "$built_bin" ] || { echo "ERROR: the build produced no $built_bin" >&2; exit 1; }
    file -b "$built_bin" | grep -q 'Mach-O 64-bit executable arm64' \
        || { echo "ERROR: $built_bin is not an arm64 Mach-O: $(file -b "$built_bin")" >&2; exit 1; }
done

# ── The bundle ──────────────────────────────────────────────────────────────
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
APP="$STAGE/$title.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/$bin"
chmod +x "$APP/Contents/MacOS/$bin"

# The engine beside the app's program, where the app looks for it.
ENGINE_PKG="$APP/Contents/MacOS"
cp "$ENGINE" "$ENGINE_PKG/$engine_bin"
chmod +x "$ENGINE_PKG/$engine_bin"
# The rig engine and its mixer, beside them.
for b in "${RIG_BINS[@]}"; do
    cp "$b" "$ENGINE_PKG/"
    chmod +x "$ENGINE_PKG/$(basename "$b")"
done
# The agent's MCP, beside them.
cp "$MCP" "$ENGINE_PKG/$mcp_bin"
chmod +x "$ENGINE_PKG/$mcp_bin"

# Only what every Mac has: nothing from /nix/store (macos-libs.sh guard).
bash "$SCRIPT_DIR/macos-libs.sh" guard "$APP/Contents/MacOS/$bin"
bash "$SCRIPT_DIR/macos-libs.sh" guard "$ENGINE_PKG/$engine_bin"
for b in "${rig_bins[@]}" "$mcp_bin"; do bash "$SCRIPT_DIR/macos-libs.sh" guard "$ENGINE_PKG/$b"; done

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
find "$APP" \( -name '*.dylib' -o -name '*.so' -o -name '*.framework' \) -print0 \
    | while IFS= read -r -d '' f; do
        codesign --force ${SIGN_FLAGS[@]+"${SIGN_FLAGS[@]}"} --options runtime --sign "$SIGN_ID" "$f"
      done
# The engine, the rig and its mixer first (inside out): programs of their
# own that open the audio device, so they carry the app's entitlements too.
for b in "$engine_bin" "${rig_bins[@]}"; do
    codesign --force ${SIGN_FLAGS[@]+"${SIGN_FLAGS[@]}"} --options runtime \
        --entitlements "$ENT" --sign "$SIGN_ID" "$ENGINE_PKG/$b"
done
# The MCP opens no device: no entitlements, the hardened runtime alone.
codesign --force ${SIGN_FLAGS[@]+"${SIGN_FLAGS[@]}"} --options runtime \
    --sign "$SIGN_ID" "$ENGINE_PKG/$mcp_bin"
codesign --force ${SIGN_FLAGS[@]+"${SIGN_FLAGS[@]}"} --options runtime \
    --entitlements "$ENT" --sign "$SIGN_ID" "$APP"
codesign --verify --deep --strict --verbose=2 "$APP"

# ── The disk image ──────────────────────────────────────────────────────────
DMG="$OUT_DIR/$title-$VERSION-macos-arm64.dmg"
DMGROOT="$STAGE/dmg"
mkdir -p "$DMGROOT"
cp -R "$APP" "$DMGROOT/"
ln -s /Applications "$DMGROOT/Applications"
rm -f "$DMG"
hdiutil create -volname "$title $VERSION" -srcfolder "$DMGROOT" -ov -format UDZO "$DMG" >/dev/null
# Gatekeeper checks the .dmg a person downloaded, not only the .app in it.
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

# What Gatekeeper itself says about the image and about the app a person drags out.
spctl -a -vv -t open --context context:primary-signature "$DMG"
MOUNT="$STAGE/mnt"
mkdir -p "$MOUNT"
hdiutil attach "$DMG" -nobrowse -readonly -mountpoint "$MOUNT" >/dev/null
trap 'hdiutil detach "$MOUNT" >/dev/null 2>&1 || true; rm -rf "$STAGE"' EXIT
spctl -a -vv -t exec "$MOUNT/$title.app" \
    || { echo "ERROR: Gatekeeper refused the app inside the image" >&2; exit 1; }
codesign -dv --verbose=2 "$MOUNT/$title.app" 2>&1 | grep -E 'Identifier|Authority|TeamIdentifier|flags|Timestamp' || true

echo "=== done: $DMG ($(du -h "$DMG" | cut -f1)) ==="
echo "dmg=$DMG"
