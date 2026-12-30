#!/usr/bin/env bash
# Studio for macOS (Apple silicon): `dx bundle` (apps/studio/Dioxus.toml)
# makes, signs and notarizes the .app and the .dmg; this adds what dx
# doesn't do. `just bundle-macos`.
#
#   -> target/desktop/Studio-<version>-macos-arm64.dmg   (signed, notarized, stapled)
#      target/desktop/Studio-<version>-macos-arm64.zip   (the stapled .app)
#
# Runs on airlock: the Developer ID identity is in the build keychain
# (fts-build.keychain, on the search list; Dioxus.toml names it), and the
# App Store Connect API key is in ~/.appstoreconnect/config.env, which this
# hands dx as APPLE_API_KEY / APPLE_API_ISSUER / APPLE_API_KEY_PATH.
#
# What dx doesn't do, and this does:
#   - build visualizer-3d, the sidecar dx copies beside `studio` (lib.sh);
#   - link zlib and libiconv from macOS, not the dev shell's (macos-libs.sh's
#     config and linker), and refuse a program that links anything from /nix/store;
#   - write Studio's Info.plist with this build's version and number;
#   - name the outputs as voyager-build.sh and swap.sh expect, and check
#     Gatekeeper takes the image.
#
# Env (all optional):
#   VERSION     X.Y.Z for the file names (default: [workspace.package]
#               version, which is also what dx writes as the app's version)
#   BUILD_NO    CFBundleVersion (default: unix time)
#   OUT_DIR     default target/desktop
#   PROFILE     cargo profile (default release-fast, the justfile's release build)
#   KEYCHAIN / KEYCHAIN_PW   the build keychain, unlocked when KEYCHAIN_PW is set
#   NOTARIZE    1 (default) notarize + staple; 0 signs only (NOT distributable)
#   APP         studio (default), ignition, session, signal or keyflow: which app's
#               apps/<app>/Dioxus.toml
set -euo pipefail
# shellcheck source=lib.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
enter_dev_shell "$@"
load_ingest_key
cd "$ROOT"

triple=aarch64-apple-darwin
VERSION="$(app_version)"
BUILD_NO="${BUILD_NO:-$(date +%s)}"
OUT_DIR="${OUT_DIR:-$ROOT/target/desktop}"
PROFILE="${PROFILE:-release-fast}"
NOTARIZE="${NOTARIZE:-1}"
KEYCHAIN="${KEYCHAIN:-fts-build.keychain}"
APP="${APP:-studio}"
case "$APP" in
    # The plug-in hosting's helpers ride with the apps that play a song's
    # own mix: Studio, Session and Keyflow.
    studio) Name=Studio; programs="studio visualizer-3d sandboxed-plugin clap-scan" ;;
    ignition) Name=Ignition; programs="ignition visualizer-3d" ;;
    # No 3D stage: the lights are Ignition's.
    session) Name=Session; programs="session sandboxed-plugin clap-scan" ;;
    # The rig alone: no 3D stage either.
    signal) Name=Signal; programs="signal" ;;
    # The charts, over the song as Session plays it: no 3D stage.
    keyflow) Name=Keyflow; programs="keyflow sandboxed-plugin clap-scan" ;;
    *) echo "ERROR: APP is studio, ignition, session, signal or keyflow, not $APP" >&2; exit 1 ;;
esac
dx="$(find_dx)"
mkdir -p "$OUT_DIR" "$ROOT/target/bundle"

# ── Signing and notarizing: dx does both, given these ──────────────────────
if [ -n "${KEYCHAIN_PW:-}" ]; then security unlock-keychain -p "$KEYCHAIN_PW" "$KEYCHAIN"; fi
unset APPLE_ID APPLE_API_KEY APPLE_API_ISSUER APPLE_API_KEY_PATH APPLE_CERTIFICATE
if [ "$NOTARIZE" = 1 ]; then
    # shellcheck disable=SC1091
    [ -f "$HOME/.appstoreconnect/config.env" ] && source "$HOME/.appstoreconnect/config.env"
    : "${ASC_KEY_ID:?ASC_KEY_ID missing (~/.appstoreconnect/config.env): needed to notarize}"
    : "${ASC_ISSUER_ID:?ASC_ISSUER_ID missing: needed to notarize}"
    : "${ASC_KEY_PATH:?ASC_KEY_PATH missing: needed to notarize}"
    export APPLE_API_KEY="$ASC_KEY_ID" APPLE_API_ISSUER="$ASC_ISSUER_ID" APPLE_API_KEY_PATH="$ASC_KEY_PATH"
fi
echo "=== $Name $VERSION (build $BUILD_NO), $PROFILE, notarize=$NOTARIZE, $dx ==="

# ── What dx bundles but doesn't make ───────────────────────────────────────
libs="$(bash "$ROOT/scripts/desktop/macos-libs.sh" config)"
[ "$APP" = session ] || [ "$APP" = signal ] || [ "$APP" = keyflow ] || build_visualizer_3d "$PROFILE" "$triple" --config "$libs"
[ "$APP" != studio ] && [ "$APP" != session ] && [ "$APP" != keyflow ] || build_plugin_helpers "$PROFILE" "$triple" --config "$libs"
if [ "$APP" = session ]; then
    encoder=target/bundle/libmp3lame.dylib
    install -m 755 "$SESSION_LAME_LIB/libmp3lame.dylib" "$encoder"
    install_name_tool -id @rpath/libmp3lame.dylib "$encoder"
    if otool -L "$encoder" | tail -n +2 | grep -q '/nix/store/'; then
        echo "ERROR: the Session MP3 encoder depends on the build host" >&2
        exit 1
    fi
fi
# Signal draws its blocks with frame faces: generated here, bundled as resources.
[ "$APP" != signal ] || build_signal_faces
sed -e "s/@VERSION@/$VERSION/" -e "s/@BUILD@/$BUILD_NO/" apps/$APP/bundle/Info.plist.in > target/bundle/Info.plist
plutil -lint target/bundle/Info.plist >/dev/null

# Signal's factory library (apps/signal/factory, its Resources): the
# captures from their private repo first.
[ "$APP" != signal ] || scripts/signal-factory-captures.sh

# ── dx bundle ──────────────────────────────────────────────────────────────
# DX_NO_RUSTC_WRAPPER: a patched dx then leaves rustc to kache (old Studio's
# nix/modules/dx-no-rustc-wrapper.patch); others ignore it.
(cd "apps/$APP" && DX_NO_RUSTC_WRAPPER=1 "$dx" bundle --platform macos --renderer native --bin "$APP" \
    --target "$triple" --profile "$PROFILE" --package-types macos --package-types dmg \
    --cargo-args="--config $libs")
made="$ROOT/target/dx/$APP/bundle/macos/macos"
app="$made/$Name.app"
dmg="$(find "$made" -maxdepth 1 -name "${Name}_*.dmg" | head -1)"
[ -d "$app" ] && [ -f "$dmg" ] || { echo "ERROR: dx made no $Name.app and .dmg in $made" >&2; exit 1; }

# ── Checks dx doesn't make ─────────────────────────────────────────────────
for program in $programs; do
    [ "$(/usr/bin/lipo -archs "$app/Contents/MacOS/$program")" = arm64 ] \
        || { echo "ERROR: $program is not an arm64 Mach-O" >&2; exit 1; }
    otool -L "$app/Contents/MacOS/$program" | awk 'NR>1' | grep '/nix/store/' >&2 \
        && { echo "ERROR: $program links libraries from /nix/store (see above)" >&2; exit 1; }
done
[ "$APP" != studio ] || [ -L "$app/Contents/MacOS/studio-mcp" ] || { echo "ERROR: no studio-mcp link in the app" >&2; exit 1; }
[ "$APP" != signal ] || scripts/signal-factory-check.sh "$app/Contents/Resources/factory"
if [ "$APP" = session ]; then
    codesign --verify --strict "$app/Contents/Frameworks/libmp3lame.dylib"
    if [ "$NOTARIZE" = 1 ]; then
        team=$(codesign -dv --verbose=4 "$app" 2>&1 | sed -n "s/^TeamIdentifier=//p")
        [ -n "$team" ] && [ "$team" != "not set" ] || exit 1
        codesign -dv --verbose=4 "$app/Contents/Frameworks/libmp3lame.dylib" 2>&1 | grep -Fx "TeamIdentifier=$team"
    fi
    find "$app/Contents/Resources" -name COPYING.txt | grep -q 'LAME/COPYING.txt'
fi
codesign --verify --deep --strict "$app"
if [ "$NOTARIZE" = 1 ]; then
    xcrun stapler validate "$dmg"
    spctl -a -vv -t exec "$app"
fi

# ── The outputs, where voyager-build.sh and swap.sh look ───────────────────
DMG="$OUT_DIR/$Name-$VERSION-macos-arm64.dmg"
ZIP="$OUT_DIR/$Name-$VERSION-macos-arm64.zip"
rm -f "$DMG" "$ZIP"
cp "$dmg" "$DMG"
(cd "$made" && ditto -c -k --keepParent "$Name.app" "$ZIP")
# Ignition's show launcher (the recital, lights only, following Live),
# staged beside the app: it runs /Applications/Ignition.app, else the one beside it;
# and install-ignition.sh, which installs the app beside it (keeping the previous).
if [ "$APP" = ignition ]; then
    cp "apps/ignition/bundle/Ignition Recital.command" "$OUT_DIR/"
    chmod +x "$OUT_DIR/Ignition Recital.command"
    cp apps/ignition/bundle/install-ignition.sh "$OUT_DIR/"
    chmod +x "$OUT_DIR/install-ignition.sh"
    echo "command=$OUT_DIR/Ignition Recital.command"
fi
[ "$NOTARIZE" = 1 ] || echo "=== NOTARIZE=0: signed only, NOT distributable ==="
echo "=== done: $DMG ($(du -h "$DMG" | cut -f1)), $ZIP ($(du -h "$ZIP" | cut -f1)) ==="
echo "dmg=$DMG"
echo "zip=$ZIP"
