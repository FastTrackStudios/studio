#!/usr/bin/env bash
# Studio for iPhone (apps/studio-ios): Home's phone layout drawn by Blitz,
# the 3D stage drawn in the app (iOS runs no second process). Old Studio's
# apps/studio/ios/build.sh, for the rewrite.
#
#   apps/studio-ios/ios/build.sh sim       a debug .app for the simulator
#   apps/studio-ios/ios/build.sh device    a release .app for a phone
#                                          (signed by whoever installs it)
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
# Prints the .app's path last. Enters the checkout's dev shell itself.
#
# dx: dioxus-cli 0.8.0-alpha.3, the version of the dioxus the workspace
# locks. The rewrite's dev shell carries none (its `dx` on PATH may be
# another program), so DX names it: old Studio's dev shell builds it from
# nix (nix/modules/dx.nix there). Without DX, `dx` on PATH is used if it is
# dioxus-cli.
#
# The env dance: nixpkgs ships a fake xcbuild `xcrun`, and the dev shell's
# SDKROOT/DEVELOPER_DIR name the macOS SDK, so an iOS build needs the real
# xcrun first on PATH, both unset, and the C compiler and linker for each
# iOS target the Xcode SDK's clang (old Studio's nix/modules/toolchain.nix
# gave these as wrappers; here they're written into target/bin-ios).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
if [ "${DEVENV_ROOT:-}" != "$root" ]; then
    exec devenv --quiet shell -- bash "${BASH_SOURCE[0]}" "$@"
fi

mode="${1:-sim}"
case "$mode" in
    sim) target=aarch64-apple-ios-sim; profile=debug; flags=() ;;
    device) target=aarch64-apple-ios; profile=release; flags=(--release) ;;
    *) echo "usage: $0 sim|device" >&2; exit 2 ;;
esac

dx="${DX:-dx}"
if ! "$dx" --version 2>/dev/null | grep -q '^dioxus 0.8.0-alpha.3'; then
    echo "no dioxus-cli 0.8.0-alpha.3: set DX to one (old Studio's dev shell has it: devenv shell -- which dx)" >&2
    exit 1
fi

bin_ios="$root/target/bin-ios"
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
# Rust's default floor (iOS 10) lacks `___chkstk_darwin`; the app's own is 16.
export IPHONEOS_DEPLOYMENT_TARGET=16.0
export CARGO_TARGET_AARCH64_APPLE_IOS_LINKER="$bin_ios/clang-iphoneos"
export CARGO_TARGET_AARCH64_APPLE_IOS_SIM_LINKER="$bin_ios/clang-iphonesimulator"
export CC_aarch64_apple_ios="$bin_ios/clang-iphoneos"
export CXX_aarch64_apple_ios="$bin_ios/clang++-iphoneos"
export CC_aarch64_apple_ios_sim="$bin_ios/clang-iphonesimulator"
export CXX_aarch64_apple_ios_sim="$bin_ios/clang++-iphonesimulator"

cd "$root/apps/studio-ios"
"$dx" build --platform ios --renderer native --target "$target" "${flags[@]}" >&2

# dx names the folder after the program.
out="$root/target/dx/studio-ios/$profile/ios"
app="$(find "$out" -maxdepth 1 -name '*.app' -type d | head -1)"
[ -n "$app" ] || { echo "no .app under $out" >&2; exit 1; }

# The stage's files, beside the program (`lights::StageFiles::bundled`):
# the venue, the fixture profiles, the stage's meshes and the recording.
data="$root/features/lighting/shared/lighting-data/data"
stage="$app/stage"
rm -rf "$stage"
mkdir -p "$stage"
cp -R "${VENUE:-$data/venues/room138-cbu}" "$stage/venue"
cp -R "$data/gdtf" "$stage/gdtf"
cp -R "$root/features/lighting/stage/stage-3d/assets" "$stage/assets"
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

# What Studio needs of iOS beyond what dx writes.
plist="$app/Info.plist"
set_key() {
    /usr/libexec/PlistBuddy -c "Delete :$1" "$plist" >/dev/null 2>&1 || true
    /usr/libexec/PlistBuddy -c "Add :$1 $2 $3" "$plist"
}
set_key CFBundleDisplayName string Studio
# An app (dx omits it; the App Store requires it) and the oldest iOS it runs.
set_key CFBundlePackageType string APPL
set_key MinimumOSVersion string 16.0
# The system's launch screen, dark like the app, so it opens without a white flash.
/usr/libexec/PlistBuddy -c "Add :UILaunchScreen dict" "$plist" >/dev/null 2>&1 || true
set_key UIUserInterfaceStyle string Dark
# The UIScene lifecycle: iOS 27 stops an app without it at launch. The
# delegate is the app's own (src/ios_scene.rs): winit, which Blitz draws
# into, does not adopt scenes itself yet.
/usr/libexec/PlistBuddy -c "Delete :UIApplicationSceneManifest" "$plist" >/dev/null 2>&1 || true
scene=":UIApplicationSceneManifest:UISceneConfigurations:UIWindowSceneSessionRoleApplication"
/usr/libexec/PlistBuddy \
    -c "Add :UIApplicationSceneManifest dict" \
    -c "Add :UIApplicationSceneManifest:UIApplicationSupportsMultipleScenes bool false" \
    -c "Add :UIApplicationSceneManifest:UISceneConfigurations dict" \
    -c "Add $scene array" \
    -c "Add $scene:0 dict" \
    -c "Add $scene:0:UISceneConfigurationName string Default" \
    -c "Add $scene:0:UISceneDelegateClassName string StudioSceneDelegate" \
    "$plist"
# The desktop engine's sACN, sent to this phone on the venue's network.
set_key NSLocalNetworkUsageDescription string "Studio shows the lights your desktop Studio sends to this phone on your network."
# No crypto beyond the system's: no export-compliance documents.
set_key ITSAppUsesNonExemptEncryption bool false
# Songs and setlists in the Files app (Documents).
set_key UIFileSharingEnabled bool true
set_key LSSupportsOpeningDocumentsInPlace bool true
[ -z "${BUILD_NO:-}" ] || set_key CFBundleVersion string "$BUILD_NO"
[ -z "${MARKETING_VER:-}" ] || set_key CFBundleShortVersionString string "$MARKETING_VER"

# The simulator runs only signed code: signed again (ad hoc) after the
# edits. A device build is signed by whoever installs it (a development
# profile for the phone, as old Studio's deploy-iphone.sh does).
if [ "$mode" = sim ]; then
    codesign --force --sign - --timestamp=none "$app" >/dev/null
fi
echo "$app"
