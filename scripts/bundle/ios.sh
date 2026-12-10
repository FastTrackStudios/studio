#!/usr/bin/env bash
# Studio for iPhone (apps/studio-ios): `dx bundle --platform ios`
# (apps/studio-ios/Dioxus.toml, which holds the Info.plist keys), plus
# what dx doesn't do. `just bundle-ios sim|device`.
#
#   sim       a debug .app for the simulator, signed ad hoc
#   device    a release .app for a phone, signed by whoever installs it
#             (a development profile for the phone, as old Studio's
#             deploy-iphone.sh does)
#
#   LIBRARY=<folder>  a show's `Songs/` and `Setlists/` (Studio's data
#       folder, e.g. a copy of voyager:/Volumes/dev-drive/studio-data/recital)
#       copied into the .app's `library/` (each song's .song, .session and
#       analysis; never its history): the app copies it into its own folder
#       on first launch when that has no setlists. Read only: the source is
#       never written.
#   VENUE=<folder>    the venue the 3D stage shows, instead of the
#       checkout's room138-cbu (e.g. Voyager's edited copy).
#
# Prints the .app's path last. On a Mac with Xcode.
#
# What dx doesn't do, and this does:
#   - Xcode's compilers: nixpkgs ships a fake xcbuild `xcrun`, and the dev
#     shell's SDKROOT/DEVELOPER_DIR name the macOS SDK, so an iOS build needs
#     the real xcrun first on PATH, both unset, and the C compiler and linker
#     for each iOS target the Xcode SDK's clang (written into target/bin-ios);
#   - the stage's files (`lights::StageFiles::bundled`) and LIBRARY's show
#     (`library::give_bundled`): dx 0.8.0-alpha.3 puts no `resources` in an
#     iOS app, so they are copied in after it;
#   - BUILD_NO / MARKETING_VER, when set, as CFBundleVersion /
#     CFBundleShortVersionString (dx writes the crate's version for both);
#   - the simulator's ad hoc signature, after those edits.
set -euo pipefail
# shellcheck source=lib.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
enter_dev_shell "$@"

mode="${1:-sim}"
case "$mode" in
    sim) target=aarch64-apple-ios-sim; profile=debug; flags=() ;;
    device) target=aarch64-apple-ios; profile=release; flags=(--release) ;;
    *) echo "usage: $0 sim|device" >&2; exit 2 ;;
esac
dx="$(find_dx)"

bin_ios="$ROOT/target/bin-ios"
mkdir -p "$bin_ios"
ln -sf /usr/bin/xcrun "$bin_ios/xcrun"
for sdk in iphoneos iphonesimulator; do
    for cc in clang clang++; do
        printf '#!/bin/sh\nexec /usr/bin/env -u SDKROOT -u DEVELOPER_DIR /usr/bin/xcrun --sdk %s %s "$@"\n' "$sdk" "$cc" > "$bin_ios/$cc-$sdk"
        chmod +x "$bin_ios/$cc-$sdk"
    done
done
export PATH="$bin_ios:$PATH"
unset DEVELOPER_DIR SDKROOT
export IPHONEOS_DEPLOYMENT_TARGET=16.0
export CARGO_TARGET_AARCH64_APPLE_IOS_LINKER="$bin_ios/clang-iphoneos"
export CARGO_TARGET_AARCH64_APPLE_IOS_SIM_LINKER="$bin_ios/clang-iphonesimulator"
export CC_aarch64_apple_ios="$bin_ios/clang-iphoneos"
export CXX_aarch64_apple_ios="$bin_ios/clang++-iphoneos"
export CC_aarch64_apple_ios_sim="$bin_ios/clang-iphonesimulator"
export CXX_aarch64_apple_ios_sim="$bin_ios/clang++-iphonesimulator"

cd "$ROOT/apps/studio-ios"
DX_NO_RUSTC_WRAPPER=1 "$dx" bundle --platform ios --renderer native --target "$target" \
    --package-types ios ${flags[@]+"${flags[@]}"} >&2

out="$ROOT/target/dx/studio-ios/$profile/ios"
app="$(find "$out" -maxdepth 1 -name '*.app' -type d | head -1)"
[ -n "$app" ] || { echo "no .app under $out" >&2; exit 1; }

# The stage's files, beside the program: the venue, the fixture profiles,
# the stage's meshes and the recording.
data="$ROOT/features/lighting/shared/lighting-data/data"
stage="$app/stage"
rm -rf "$stage"
mkdir -p "$stage"
cp -R "${VENUE:-$data/venues/room138-cbu}" "$stage/venue"
cp -R "$data/gdtf" "$stage/gdtf"
cp -R "$ROOT/features/lighting/stage/stage-3d/assets" "$stage/assets"
cp "$data/goldens/out-of-the-black.frames.zz" "$stage/lights.frames.zz"

# The show the app opens on (`library::give_bundled`), when LIBRARY names one.
rm -rf "$app/library"
if [ -n "${LIBRARY:-}" ]; then
    [ -d "$LIBRARY/Setlists" ] || { echo "LIBRARY=$LIBRARY has no Setlists folder" >&2; exit 1; }
    mkdir -p "$app/library/Songs" "$app/library/Setlists"
    cp "$LIBRARY"/Setlists/*.setlist "$app/library/Setlists/"
    for song in "$LIBRARY"/Songs/*/; do
        name="$(basename "$song")"
        mkdir -p "$app/library/Songs/$name"
        find "$song" -maxdepth 1 -type f \( -name '*.session' -o -name '*.song' -o -name '*.analysis.json' \) -exec cp {} "$app/library/Songs/$name/" \;
    done
fi

plist="$app/Info.plist"
[ -z "${BUILD_NO:-}" ] || /usr/libexec/PlistBuddy -c "Set :CFBundleVersion $BUILD_NO" "$plist"
[ -z "${MARKETING_VER:-}" ] || /usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $MARKETING_VER" "$plist"
plutil -lint "$plist" >/dev/null

if [ "$mode" = sim ]; then
    codesign --force --sign - --timestamp=none "$app" >/dev/null
fi
echo "$app"
