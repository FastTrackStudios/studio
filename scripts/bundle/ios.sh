#!/usr/bin/env bash
# Studio for iPhone (apps/studio's `studio-ios`: `studio` with the `phone` feature,
# under the iPhone app's name, docs/one-app.md):
# `dx bundle --platform ios` (apps/studio/Dioxus.toml's [ios] and
# [ios.plist], which hold the Info.plist keys), plus what dx doesn't do. `just bundle-ios sim|device`.
#
#   sim       a debug .app for the simulator, signed ad hoc
#   sim-release  the same, built release: the stage at its real speed
#   device    a release .app for a phone, signed by whoever installs it
#             (a development profile for the phone, as old Studio's
#             deploy-iphone.sh does)
#   check     no .app: whether Session, Ignition, Signal and Keyflow (or the
#             APPS named) compile for a phone at all. Before every release's
#             tag (`just check-ios`): nothing else builds for iOS until the
#             bundles do.
#
#   LIBRARY=<folder>  a show's `Songs/` and `Setlists/` (Studio's data
#       folder, e.g. a copy of voyager:/Volumes/dev-drive/studio-data/recital)
#       copied into the .app's `library/` (each song's .song, .session,
#       analysis and light shows, `Ignition/*.ignition`; never its
#       history): the factory library, which the app makes its own
#       folder's copy of whenever the bundle differs from the one it last
#       gave, keeping the phone's edits as `<name>.user-<stamp>`
#       (`library::refresh_bundled`). Read only: the source is
#       never written. Each song's reference audio (what the phone's engine
#       plays: the set heard by its references) is encoded small, AAC at
#       PROXY_KBPS (128), as `Proxies/<n>.m4a` in the song's folder, and the
#       copied session pointed at it (`library-proxies`); encoded proxies are
#       kept in target/ios-proxies, so a rebuild doesn't encode them again.
#       Other tracks' audio stays off the phone until Drive syncs it.
#   PROXIES=0|1  encode those reference proxies (default 1, Ignition too:
#       on its own clock it plays each song's reference while its lights
#       are made; 0 leaves them out).
#   MEDIA_MAP=<from>=<to>  where the sessions' audio is on this Mac, when
#       not where the sessions say (the recital's sessions name voyager's
#       `/Volumes/dev-drive/Ableton/...`): each source starting with <from>
#       is read from <to> instead. A source that isn't there is said and
#       left out (that song plays silent on the phone).
#   VENUE=<folder>    the venue the 3D stage shows, instead of the
#       checkout's room138-cbu (e.g. Voyager's edited copy).
#   OTLP_ENDPOINT=<url>  the OTLP/HTTP collector the phone sends its
#       telemetry and earlier launches' crash reports to (`crash`), written
#       as Info.plist's StudioOtlpEndpoint. Unset: none, nothing exported.
#       The phone must reach it: battleship forwards its tailnet :4318 to
#       its collector (`tailscale serve --tcp 4318`), so
#       OTLP_ENDPOINT=http://100.68.255.30:4318. A launch's
#       OTEL_EXPORTER_OTLP_ENDPOINT still wins.
#
# Prints the .app's path last. On a Mac with Xcode.
#
# What dx doesn't do, and this does:
#   - Xcode's compilers: nixpkgs ships a fake xcbuild `xcrun`, and the dev
#     shell's SDKROOT/DEVELOPER_DIR name the macOS SDK, so an iOS build needs
#     the real xcrun first on PATH, both unset, and the C compiler and linker
#     for each iOS target the Xcode SDK's clang (written into target/bin-ios);
#   - the stage's files (`lights::StageFiles::bundled`), the lighting data
#     Ignition's engine reads (`lighting_data::root`) and LIBRARY's show
#     (`library::refresh_bundled`): dx 0.8.0-alpha.3 puts no `resources` in an
#     iOS app, so they are copied in after it;
#   - CFBundleShortVersionString = MARKETING_VER (default: lib.sh
#     `app_version`, the family's CalVer) and CFBundleVersion = BUILD_NO
#     (default: unix time); dx would write the crate's version for both;
#   - the simulator's ad hoc signature, after those edits.
set -euo pipefail
# shellcheck source=lib.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
enter_dev_shell "$@"
load_ingest_key

mode="${1:-sim}"
# Which app (docs/apps.md): studio (default; app.fasttrackstudio.studio.rewrite)
# ignition (apps/ignition's `ignition-ios`; app.fasttrackstudio.ignition),
# session (apps/session's `session-ios`; app.fasttrackstudio.session) or
# signal (apps/signal's `signal-ios`; app.fasttrackstudio.signal: no stage,
# no lighting data, no LIBRARY; it gives itself the made-up set) or
# keyflow (apps/keyflow's `keyflow-ios`; app.fasttrackstudio.keyflow: none
# of those either, and the piano, KEYFLOW_PIANO or the content folder's).
APP="${APP:-studio}"
case "$APP" in
    studio) bundle_id_default=app.fasttrackstudio.studio.rewrite ;;
    ignition) bundle_id_default=app.fasttrackstudio.ignition ;;
    session) bundle_id_default=app.fasttrackstudio.session ;;
    signal) bundle_id_default=app.fasttrackstudio.signal ;;
    keyflow) bundle_id_default=app.fasttrackstudio.keyflow ;;
    *) echo "APP is studio, ignition, session, signal or keyflow, not $APP" >&2; exit 2 ;;
esac
# Ignition plays no audio: no reference proxies unless asked.
proxies="${PROXIES:-1}"
# The proxies' tool, built for this Mac before the iOS compilers take over.
if [ -n "${LIBRARY:-}" ] && [ "$proxies" = 1 ]; then
    cargo build -q -p studio-ios-assembly --bin library-proxies >&2
    proxies_tool="$ROOT/target/debug/library-proxies"
fi
case "$mode" in
    sim) target=aarch64-apple-ios-sim; profile=debug; flags=() ;;
    sim-release) target=aarch64-apple-ios-sim; profile=release; flags=(--release) ;;
    device) target=aarch64-apple-ios; profile=release; flags=(--release) ;;
    check) ;;
    *) echo "usage: $0 sim|sim-release|device|check" >&2; exit 2 ;;
esac
[ "$mode" = check ] || dx="$(find_dx)"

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

# An app's features on a phone. Signal's own default is its agents' side,
# which is a desktop's (docs/signal/mcp.md).
features_of() {
    [ "$1" != signal ] || echo --no-default-features
    echo --features phone
}

if [ "$mode" = check ]; then
    cd "$ROOT"
    failed=""
    for app in ${APPS:-session ignition signal keyflow}; do
        # The package is `<app>-app`, but Ignition's and Studio's.
        case "$app" in ignition | studio) package="$app" ;; *) package="$app-app" ;; esac
        echo "=== $app for iOS" >&2
        # shellcheck disable=SC2046 # words, each an argument
        cargo check --locked -p "$package" --bin "$app-ios" $(features_of "$app") --target aarch64-apple-ios >&2 || failed="$failed $app"
    done
    [ -z "$failed" ] || { echo "ERROR: doesn't compile for iOS:$failed" >&2; exit 1; }
    echo "every app compiles for iOS"
    exit 0
fi

# Signal's factory library is a resource (apps/signal/Dioxus.toml): its
# captures first, as the Mac's.
[ "$APP" != signal ] || "$ROOT/scripts/signal-factory-captures.sh" >&2

cd "$ROOT/apps/$APP"
# shellcheck disable=SC2046 # words, each an argument
DX_NO_RUSTC_WRAPPER=1 "$dx" bundle --platform ios --renderer native --target "$target" \
    --package-types ios --bin "$APP-ios" $(features_of "$APP") ${flags[@]+"${flags[@]}"} >&2

# Where TestFlight's signing (airlock's sign.sh) takes the .app from.
out="$ROOT/target/dx/$APP-ios/$profile/ios"
app="$(find "$out" -maxdepth 1 -name '*.app' -type d | head -1)"
[ -n "$app" ] || { echo "no .app under $out" >&2; exit 1; }

# Keyflow plays on the Salamander Grand, which is content and not in git
# (THIRD_PARTY.md): beside the program, with its CC-BY credit.
if [ "$APP" = keyflow ]; then
    pack="${KEYFLOW_PIANO:-}"
    for dir in "${XDG_DATA_HOME:-$HOME/.local/share}" "$HOME/Library/Application Support"; do
        [ -n "$pack" ] || [ ! -f "$dir/FastTrackStudio/content/Salamander Grand.signalpack" ] || pack="$dir/FastTrackStudio/content/Salamander Grand.signalpack"
    done
    [ -f "$pack" ] || { echo "no piano: set KEYFLOW_PIANO to the 'Salamander Grand.signalpack' file (THIRD_PARTY.md says how it's made)" >&2; exit 1; }
    rm -rf "$app/piano"
    mkdir -p "$app/piano"
    cp "$pack" "$app/piano/Salamander Grand.signalpack"
    cp "$ROOT/apps/keyflow/piano/NOTICE.txt" "$ROOT/licenses/CC-BY-3.0-Salamander-Grand-Piano.txt" "$app/piano/"
    echo "piano: $(shasum -a 256 "$app/piano/Salamander Grand.signalpack" | cut -c1-16)" >&2
fi

# Wherever dx put it, the app looks for it (apps/signal/src/factory.rs).
if [ "$APP" = signal ]; then
    factory="$(find "$app" -type d -name factory | head -1)"
    "$ROOT/scripts/signal-factory-check.sh" "${factory:-$app/factory}" >&2
fi

# Signal and Keyflow have no stage, no lights and no bundled show: done once signed.
if [ "$APP" != signal ] && [ "$APP" != keyflow ]; then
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

# The lighting data Ignition's engine reads on the phone (`here`): the
# venues a session pairs with by name, the profiles, the fixture types
# (`lighting_data::root`, `<app>/lighting-data`). The fixture profiles are
# the stage's copy above, not again.
rm -rf "$app/lighting-data"
mkdir -p "$app/lighting-data/data"
for part in "$data"/*; do
    [ "$(basename "$part")" = gdtf ] || cp -R "$part" "$app/lighting-data/data/"
done

# The show the app opens on (`library::refresh_bundled`), when LIBRARY names one.
rm -rf "$app/library"
if [ -n "${LIBRARY:-}" ]; then
    [ -d "$LIBRARY/Setlists" ] || { echo "LIBRARY=$LIBRARY has no Setlists folder" >&2; exit 1; }
    mkdir -p "$app/library/Songs" "$app/library/Setlists"
    cp "$LIBRARY"/Setlists/*.setlist "$app/library/Setlists/"
    for song in "$LIBRARY"/Songs/*/; do
        name="$(basename "$song")"
        mkdir -p "$app/library/Songs/$name"
        find "$song" -maxdepth 1 -type f \( -name '*.session' -o -name '*.song' -o -name '*.analysis.json' \) -exec cp {} "$app/library/Songs/$name/" \;
        # Its light shows (`Ignition/<name>.ignition`, the one its session's
        # `light-show` line names joined in when the engine opens it): the
        # programmed show the phone's stage plays. Backups (`*.bak-*`) stay.
        if [ -d "$song/Ignition" ]; then
            mkdir -p "$app/library/Songs/$name/Ignition"
            find "$song/Ignition" -maxdepth 1 -type f -name '*.ignition' -exec cp {} "$app/library/Songs/$name/Ignition/" \;
        fi
    done
    # Each song's reference audio, as a small proxy beside its session
    # (in the copy above: the tool never touches LIBRARY itself).
    if [ "$proxies" = 1 ]; then
    cache="$ROOT/target/ios-proxies"
    mkdir -p "$cache"
    missing=0
    while IFS=$'\t' read -r folder source proxy; do
        from="$source"
        if [ -n "${MEDIA_MAP:-}" ] && [ "${source#"${MEDIA_MAP%%=*}"}" != "$source" ]; then
            from="${MEDIA_MAP#*=}${source#"${MEDIA_MAP%%=*}"}"
        fi
        if [ ! -f "$from" ]; then
            echo "no reference audio for $(basename "$folder"): $from" >&2
            missing=$((missing + 1))
            continue
        fi
        # By what's in it: a mix bounced again can have the same name and size.
        key="$(printf '%s %s' "$(shasum < "$from")" "${PROXY_KBPS:-128}" | shasum | cut -c1-16)"
        if [ ! -f "$cache/$key.m4a" ]; then
            afconvert -f m4af -d aac -b "$(( ${PROXY_KBPS:-128} * 1000 ))" "$from" "$cache/$key.m4a.part"
            mv "$cache/$key.m4a.part" "$cache/$key.m4a"
        fi
        mkdir -p "$(dirname "$folder/$proxy")"
        cp "$cache/$key.m4a" "$folder/$proxy"
    done < <("$proxies_tool" "$app/library")
    echo "reference proxies: $(find "$app/library" -name '*.m4a' | wc -l | tr -d ' ') ($(du -sh "$app/library" | cut -f1) library), $missing missing" >&2
    else
        echo "no reference proxies (PROXIES=0): $(du -sh "$app/library" | cut -f1) library" >&2
    fi
fi
fi

plist="$app/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleVersion ${BUILD_NO:-$(date +%s)}" "$plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString ${MARKETING_VER:-$(app_version)}" "$plist"
/usr/libexec/PlistBuddy -c "Delete :StudioOtlpEndpoint" "$plist" 2>/dev/null || true
[ -z "${OTLP_ENDPOINT:-}" ] || /usr/libexec/PlistBuddy -c "Add :StudioOtlpEndpoint string $OTLP_ENDPOINT" "$plist"
# The phone's identifier ([bundle]'s is the Mac app's): beside old Studio's
# on the same phone. TestFlight's upload signs it as the existing record.
/usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier ${IOS_BUNDLE_ID:-$bundle_id_default}" "$plist"
plutil -lint "$plist" >/dev/null

if [ "$target" = aarch64-apple-ios-sim ]; then
    codesign --force --sign - --timestamp=none "$app" >/dev/null
fi
echo "$app"
