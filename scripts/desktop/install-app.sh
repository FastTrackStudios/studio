#!/usr/bin/env bash
# Session, Keyflow or Ignition installed for this person: `just install-session`,
# `just install-keyflow`, `just install-ignition` (APP=session|keyflow|ignition:
# <app>, and <App> its name).
# Signal too on a Mac (APP=signal); its Linux one is `just install-signal`.
#
# On a Mac: the signed <App>.app (APP=<app> scripts/bundle/macos.sh, or a
# zip of it made elsewhere: ZIP=<<App>-...-macos-arm64.zip>, which needs no
# checkout's build) swapped into /Applications/<App>.app:
#
#   /Applications/<App>.app                      the new build
#   /Applications/<App> (previous <v>).app       the one it replaced
#   ~/.local/bin/<app>  -> /Applications/<App>.app/Contents/MacOS/<app>
#
# Only <App>.app's own processes are stopped (by their exact path), and
# no other app is touched.
#
# On Linux: the release build under the home folder, nothing system-wide,
# one folder per commit it's built from (<rev>, its short hash):
#
#   ~/.local/share/<app>-linux/<rev>/<app>       the binary
#   ~/.local/share/<app>-linux/<rev>/sandboxed-plugin, clap-scan
#                                                Session only: the plug-in
#                                                hosting's helpers, run from
#                                                beside it
#   ~/.local/share/<app>-linux/<rev>/visualizer-3d
#                                                Ignition only: the 3D stage
#   ~/.local/share/<app>-linux/<rev>/run-<app>   how it starts
#   ~/.local/share/<app>-linux/<rev>/<app>.png   its icon
#   ~/.local/bin/<app>                   -> that build's run-<app>
#   ~/.local/share/applications/<app>.desktop    the launcher's entry
#
# Each build keeps its folder, so going back is pointing the link at an
# older one. run-<app> starts the binary with the window's libraries
# (Wayland, X11, Vulkan) as the dev shell names them in the nix store:
# devenv keeps those alive while this checkout's shell is around.
#
# Env: APP (session, keyflow, ignition; signal on a Mac), ZIP (Mac: install this zip, building
# nothing), PROFILE (Linux, default release), PREFIX (default ~/.local),
# APPLICATIONS (Mac, default /Applications).
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

APP="${APP:-}"
case "$APP" in
    session)
        Name=Session
        packages=(session-app sandboxed-plugin clap-host)
        # With the helpers the engine runs from beside its program
        # (`studio_assembly::effects::helper`): without `sandboxed-plugin` every
        # third-party plug-in fails to load ("No such file or directory").
        helpers=(sandboxed-plugin clap-scan)
        icon=apps/session/bundle/ios/Assets.xcassets/AppIcon.appiconset/icon-1024.png
        generic="Recording and arranging"
        comment="Session: the setlists, the songs and the show's timeline"
        wm_class=session
        ;;
    keyflow)
        Name=Keyflow
        packages=(keyflow-app)
        helpers=()
        icon=apps/keyflow/bundle/icon.png
        generic="Chord charts"
        comment="Keyflow: Master Rhythm Charts, engraved and edited"
        # The window's app id (apps/keyflow/src/desktop.rs).
        wm_class=app.fasttrackstudio.keyflow
        ;;
    ignition)
        Name=Ignition
        packages=(ignition visualizer-3d)
        # The 3D stage, a program of its own run from beside Ignition's.
        helpers=(visualizer-3d)
        icon=apps/ignition/bundle/ios/Assets.xcassets/AppIcon.appiconset/icon-1024.png
        generic="Stage lighting"
        comment="Ignition: the songs' light shows, the busk and the 3D stage"
        wm_class=studio
        ;;
    signal)
        Name=Signal
        [ "$(uname -s)" = Darwin ] || { echo "ERROR: Signal on Linux is \`just install-signal\`" >&2; exit 1; }
        ;;
    *) echo "ERROR: APP is session, keyflow, ignition or signal, not '$APP'" >&2; exit 1 ;;
esac
export APP

# The zip's <App>.app swapped into $APPLICATIONS, the one before kept
# beside it as "<App> (previous <version>).app".
install_mac() {
    local zip="$1" applications="${APPLICATIONS:-/Applications}" prefix="${PREFIX:-$HOME/.local}"
    local app="$applications/$Name.app" unpacked new old pid
    [ -f "$zip" ] || { echo "ERROR: no zip at $zip" >&2; exit 1; }
    unpacked="$(mktemp -d)"
    ditto -x -k "$zip" "$unpacked"
    new="$(find "$unpacked" -maxdepth 2 -name "$Name.app" -type d | head -1)"
    [ -n "$new" ] && [ -x "$new/Contents/MacOS/$APP" ] || { echo "ERROR: no $Name.app in $zip" >&2; exit 1; }
    codesign --verify --deep --strict "$new"
    for pid in $(pgrep -f "^$app/Contents/MacOS/" || true); do kill "$pid" || true; done
    for _ in $(seq 1 40); do pgrep -f "^$app/Contents/MacOS/" >/dev/null || break; sleep 0.25; done
    if [ -d "$app" ]; then
        old="$(defaults read "$app/Contents/Info.plist" CFBundleShortVersionString 2>/dev/null || echo unknown)"
        rm -rf "$applications/$Name (previous $old).app"
        mv "$app" "$applications/$Name (previous $old).app"
        echo "previous=$applications/$Name (previous $old).app"
    fi
    ditto "$new" "$app"
    rm -rf "$unpacked"
    mkdir -p "$prefix/bin"
    ln -sfn "$app/Contents/MacOS/$APP" "$prefix/bin/$APP"
    echo "installed=$app $(defaults read "$app/Contents/Info.plist" CFBundleShortVersionString)"
    echo "link=$prefix/bin/$APP"
}

if [ "$(uname -s)" = Darwin ] && [ -n "${ZIP:-}" ]; then
    install_mac "$ZIP"
    exit 0
fi

# shellcheck source=../bundle/lib.sh
source "$here/../bundle/lib.sh"
enter_dev_shell "$@"
load_ingest_key
cd "$ROOT"

if [ "$(uname -s)" = Darwin ]; then
    made="$(bash scripts/bundle/macos.sh | tee /dev/stderr | sed -n 's/^zip=//p' | tail -1)"
    install_mac "$made"
    exit 0
fi
[ "$(uname -s)" = Linux ] || { echo "install-$APP is for a Mac or Linux" >&2; exit 1; }

PROFILE="${PROFILE:-release}"
VERSION="$(app_version)"
PREFIX="${PREFIX:-$HOME/.local}"
rev="$(git -C "$ROOT" rev-parse --short=12 HEAD)"
[ -z "$(git -C "$ROOT" status --porcelain --untracked-files=no)" ] || rev="$rev-dirty"
home="$PREFIX/share/$APP-linux/$rev"
echo "=== $Name $VERSION at $rev ($PROFILE) into $home ==="

build=()
for package in "${packages[@]}"; do build+=(-p "$package"); done
for bin in "$APP" ${helpers[@]+"${helpers[@]}"}; do build+=(--bin "$bin"); done
cargo build --profile "$PROFILE" "${build[@]}"
built="$ROOT/target/$PROFILE/$APP"
[ -x "$built" ] || { echo "ERROR: no binary at $built" >&2; exit 1; }

mkdir -p "$home" "$PREFIX/bin" "$PREFIX/share/applications"
if [ "$APP" = session ]; then
    install -m 755 "$SESSION_LAME_LIB/libmp3lame.so.0" "$home/libmp3lame.so.0.new"
    mv -f "$home/libmp3lame.so.0.new" "$home/libmp3lame.so.0"
    install -Dm644 -t "$home/LAME" apps/session/bundle/LAME/*.txt
fi
# A new file, then a rename: one running from this folder keeps its own.
install -m 755 "$built" "$home/$APP.new" && mv -f "$home/$APP.new" "$home/$APP"
for helper in ${helpers[@]+"${helpers[@]}"}; do
    install -m 755 "$ROOT/target/$PROFILE/$helper" "$home/$helper.new" && mv -f "$home/$helper.new" "$home/$helper"
done
install -m 644 "$ROOT/$icon" "$home/$APP.png"
if [ "$APP" = ignition ]; then
    # Where Ignition and its 3D stage look for the venues, fixtures and
    # models on Linux: `../lib/Studio` from the program. Without them the
    # program reads this checkout's, and shows no stage once that is gone.
    shared="$PREFIX/share/$APP-linux/lib/Studio"
    mkdir -p "$shared/visualizer-3d-assets" "$shared/lighting-data/data"
    cp -RLf apps/ignition/bundle/visualizer-3d-assets/. "$shared/visualizer-3d-assets/"
    cp -RLf features/lighting/shared/lighting-data/data/. "$shared/lighting-data/data/"
fi

drivers="$(ls "${STUDIO_VK_ICD_DIR:-/nonexistent}"/*.json 2>/dev/null | paste -sd: || true)"
cat > "$home/run-$APP" <<EOF
#!/usr/bin/env bash
# $Name $VERSION at $rev, with the window's libraries this checkout's dev shell named.
export LD_LIBRARY_PATH="${STUDIO_WINDOW_LIBRARY_PATH:-}\${LD_LIBRARY_PATH:+:\$LD_LIBRARY_PATH}"
export VK_ADD_DRIVER_FILES="$drivers\${VK_ADD_DRIVER_FILES:+:\$VK_ADD_DRIVER_FILES}"
exec "$home/$APP" "\$@"
EOF
chmod 755 "$home/run-$APP"
ln -sfn "$home/run-$APP" "$PREFIX/bin/$APP"

cat > "$PREFIX/share/applications/$APP.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=$Name
GenericName=$generic
Comment=$comment
Exec=$PREFIX/bin/$APP %f
Icon=$home/$APP.png
Terminal=false
Categories=AudioVideo;Audio;Music;
StartupWMClass=$wm_class
EOF
command -v update-desktop-database >/dev/null && update-desktop-database -q "$PREFIX/share/applications" || true

echo "binary=$home/$APP"
echo "link=$PREFIX/bin/$APP"
echo "launcher=$PREFIX/share/applications/$APP.desktop"
