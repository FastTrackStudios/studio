#!/usr/bin/env bash
# An iPhone app of the family (docs/apps.md) to TestFlight, as its existing
# App Store Connect record, internal testers only. Studio's own flow
# (airlock's ~/tf-rewrite-2/sign.sh) made general: the .app scripts/bundle/ios.sh
# built in `device` mode, signed as the record's bundle id with its App
# Store profile, its own icons compiled in, then validated or uploaded.
#
#   APP=ignition|session|signal|keyflow scripts/bundle/testflight.sh
#
#   MARKETING_VER    the version shown (default: lib.sh `app_version`, the
#                    family's CalVer, e.g. 26.12.0); never set per app
#   BUILD_NO         the build number (default: unix time)
#
#   UPLOAD=1         upload (else validate only)
#   TESTED=<file>    What to Test, set once the build is processed, and the
#                    build added to the app's internal group(s) (testflight.rb)
#   KEYCHAIN         the signing keychain, unlocked by the caller
#                    (default fts-build.keychain)
#
# Reads ASC_KEY_ID, ASC_ISSUER_ID, ASC_KEY_PATH (~/.appstoreconnect/config.env).
# On a Mac with Xcode. Writes only under target/testflight/<app>.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
APP="${APP:?APP is ignition, session, signal or keyflow}"
case "$APP" in
    ignition) Name=Ignition; bundle=app.fasttrackstudio.ignition ;;
    session) Name=Session; bundle=app.fasttrackstudio.session ;;
    signal) Name=Signal; bundle=app.fasttrackstudio.signal ;;
    keyflow) Name=Keyflow; bundle=app.fasttrackstudio.keyflow ;;
    *) echo "APP is ignition, session, signal or keyflow, not $APP" >&2; exit 2 ;;
esac
# shellcheck source=lib.sh
source "$ROOT/scripts/bundle/lib.sh"
MARKETING_VER="${MARKETING_VER:-$(app_version)}"
BUILD_NO="${BUILD_NO:-$(date +%s)}"
KEYCHAIN="${KEYCHAIN:-fts-build.keychain}"
SIGN_ID="Apple Distribution: CODY JAMES WRIGHT (28C2G63DA7)"
asc() { ruby "$ROOT/scripts/bundle/testflight.rb" "$@"; }

src="$ROOT/target/dx/$APP-ios/release/ios/$Name.app"
[ -d "$src" ] || { echo "no $src: build it first (APP=$APP scripts/bundle/ios.sh device)" >&2; exit 1; }
work="$ROOT/target/testflight/$APP"
rm -rf "$work" && mkdir -p "$work/Payload"
app="$work/Payload/$Name.app"
cp -R "$src" "$app"

plist="$app/Info.plist"
pb() { /usr/libexec/PlistBuddy -c "$1" "$plist"; }
add_str() { pb "Add :$1 string $2" 2>/dev/null || pb "Set :$1 $2"; }
pb "Set :CFBundleIdentifier $bundle"
add_str CFBundleDisplayName "$Name"
pb "Set :CFBundleVersion $BUILD_NO"
pb "Set :CFBundleShortVersionString $MARKETING_VER"
pb "Delete :CFBundleSupportedPlatforms" 2>/dev/null || true
pb "Add :CFBundleSupportedPlatforms array"; pb "Add :CFBundleSupportedPlatforms:0 string iPhoneOS"
# What App Store Connect checks the build was made with.
dev="$(xcode-select -p)"
sdk="$dev/Platforms/iPhoneOS.platform/Developer/SDKs/iPhoneOS.sdk"
sdk_ver="$(/usr/libexec/PlistBuddy -c "Print :Version" "$sdk/SDKSettings.plist")"
sdk_build="$(/usr/libexec/PlistBuddy -c "Print :ProductBuildVersion" "$dev/Platforms/iPhoneOS.platform/version.plist" 2>/dev/null || true)"
xroot="${dev%/Contents/Developer}"
xcode_build="$(/usr/libexec/PlistBuddy -c "Print :ProductBuildVersion" "$xroot/Contents/version.plist")"
xcode_ver="$(xcodebuild -version | awk '/^Xcode/{print $2}')"
dtxcode="$(echo "$xcode_ver" | awk -F. '{printf "%02d%d%d", $1, ($2==""?0:$2), ($3==""?0:$3)}')"
add_str DTPlatformName iphoneos; add_str DTPlatformVersion "$sdk_ver"; add_str DTPlatformBuild "$sdk_build"
add_str DTSDKName "iphoneos$sdk_ver"; add_str DTSDKBuild "$sdk_build"; add_str DTXcode "$dtxcode"
add_str DTXcodeBuild "$xcode_build"; add_str DTCompiler com.apple.compilers.llvm.clang.1_0
add_str BuildMachineOSBuild "$(sw_vers -buildVersion)"

# The app's own icons (apps/<app>/bundle/ios, from its old app's catalog).
xcrun actool "$ROOT/apps/$APP/bundle/ios/Assets.xcassets" --compile "$app" --platform iphoneos \
    --minimum-deployment-target 16.0 --app-icon AppIcon --output-partial-info-plist "$work/icon.plist" > "$work/actool.log" 2>&1 || true
[ -f "$app/Assets.car" ] || { echo "no Assets.car:" >&2; tail "$work/actool.log" >&2; exit 1; }
pb "Merge $work/icon.plist"; add_str CFBundleIconName AppIcon
plutil -lint "$plist"

# The record's App Store profile, its entitlements, and the signature.
asc profile "$bundle" "$work/profile.mobileprovision"
cp "$work/profile.mobileprovision" "$app/embedded.mobileprovision"
security cms -D -i "$work/profile.mobileprovision" > "$work/profile.plist"
/usr/libexec/PlistBuddy -x -c "Print :Entitlements" "$work/profile.plist" > "$work/ent.plist"
find "$app" \( -name "*.dylib" -o -name "*.framework" \) -print0 | while IFS= read -r -d "" f; do
    codesign --force --keychain "$KEYCHAIN" --sign "$SIGN_ID" --timestamp "$f"
done
codesign --force --keychain "$KEYCHAIN" --sign "$SIGN_ID" --entitlements "$work/ent.plist" --timestamp "$app"
codesign --verify --deep --strict "$app"
(cd "$work" && ditto -c -k --sequesterRsrc --keepParent Payload "$Name.ipa")
ls -la "$work/$Name.ipa"

if [ "${UPLOAD:-0}" = 1 ]; then
    xcrun altool --upload-app -t ios -f "$work/$Name.ipa" --apiKey "$ASC_KEY_ID" --apiIssuer "$ASC_ISSUER_ID"
    if [ -n "${TESTED:-}" ]; then
        # Processing takes minutes; bounded, then What to Test and the group.
        for _ in $(seq 1 60); do
            state="$(asc state "$bundle" "$BUILD_NO")"
            echo "build $BUILD_NO: $state"
            [ "$state" = VALID ] && break
            sleep 30
        done
        [ "$state" = VALID ] && asc tested "$bundle" "$BUILD_NO" "$TESTED"
    fi
else
    xcrun altool --validate-app -t ios -f "$work/$Name.ipa" --apiKey "$ASC_KEY_ID" --apiIssuer "$ASC_ISSUER_ID"
fi
echo "DONE $Name $MARKETING_VER ($BUILD_NO)"
