#!/usr/bin/env bash
# Session installed for this person: `just install-session`.
#
# On a Mac: the signed Session.app (APP=session scripts/bundle/macos.sh, or
# a zip of it made elsewhere: ZIP=<Session-…-macos-arm64.zip>, which needs
# no checkout's build) swapped into /Applications/Session.app:
#
#   /Applications/Session.app                      the new build
#   /Applications/Session (previous <v>).app       the one it replaced
#   ~/.local/bin/session  -> /Applications/Session.app/Contents/MacOS/session
#
# Only Session.app's own processes are stopped (by their exact path), and
# no other app is touched.
#
# On Linux: the release build under the home folder, nothing system-wide,
# one folder per commit it's built from (<rev>, its short hash):
#
#   ~/.local/share/session-linux/<rev>/session      the binary
#   ~/.local/share/session-linux/<rev>/sandboxed-plugin, clap-scan
#                                                   the plug-in hosting's
#                                                   helpers, run from beside it
#   ~/.local/share/session-linux/<rev>/run-session  how it starts
#   ~/.local/share/session-linux/<rev>/session.png  its icon
#   ~/.local/bin/session                  -> that build's run-session
#   ~/.local/share/applications/session.desktop   the launcher's entry
#
# Each build keeps its folder, so going back is pointing the link at an
# older one. run-session starts the binary with the window's libraries
# (Wayland, X11, Vulkan) as the dev shell names them in the nix store:
# devenv keeps those alive while this checkout's shell is around.
#
# Env: ZIP (Mac: install this zip, building nothing), PROFILE (Linux,
# default release), PREFIX (default ~/.local), APPLICATIONS (Mac, default
# /Applications).
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# The zip's Session.app swapped into $APPLICATIONS, the one before kept
# beside it as "Session (previous <version>).app".
install_mac() {
    local zip="$1" applications="${APPLICATIONS:-/Applications}" prefix="${PREFIX:-$HOME/.local}"
    local app="$applications/Session.app" unpacked new old pid
    [ -f "$zip" ] || { echo "ERROR: no zip at $zip" >&2; exit 1; }
    unpacked="$(mktemp -d)"
    ditto -x -k "$zip" "$unpacked"
    new="$(find "$unpacked" -maxdepth 2 -name 'Session.app' -type d | head -1)"
    [ -n "$new" ] && [ -x "$new/Contents/MacOS/session" ] || { echo "ERROR: no Session.app in $zip" >&2; exit 1; }
    codesign --verify --deep --strict "$new"
    for pid in $(pgrep -f "^$app/Contents/MacOS/" || true); do kill "$pid" || true; done
    for _ in $(seq 1 40); do pgrep -f "^$app/Contents/MacOS/" >/dev/null || break; sleep 0.25; done
    if [ -d "$app" ]; then
        old="$(defaults read "$app/Contents/Info.plist" CFBundleShortVersionString 2>/dev/null || echo unknown)"
        rm -rf "$applications/Session (previous $old).app"
        mv "$app" "$applications/Session (previous $old).app"
        echo "previous=$applications/Session (previous $old).app"
    fi
    ditto "$new" "$app"
    rm -rf "$unpacked"
    mkdir -p "$prefix/bin"
    ln -sfn "$app/Contents/MacOS/session" "$prefix/bin/session"
    echo "installed=$app $(defaults read "$app/Contents/Info.plist" CFBundleShortVersionString)"
    echo "link=$prefix/bin/session"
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
    made="$(APP=session bash scripts/bundle/macos.sh | tee /dev/stderr | sed -n 's/^zip=//p' | tail -1)"
    install_mac "$made"
    exit 0
fi
[ "$(uname -s)" = Linux ] || { echo "install-session is for a Mac or Linux" >&2; exit 1; }

PROFILE="${PROFILE:-release}"
VERSION="$(app_version)"
PREFIX="${PREFIX:-$HOME/.local}"
rev="$(git -C "$ROOT" rev-parse --short=12 HEAD)"
[ -z "$(git -C "$ROOT" status --porcelain --untracked-files=no)" ] || rev="$rev-dirty"
home="$PREFIX/share/session-linux/$rev"
echo "=== Session $VERSION at $rev ($PROFILE) into $home ==="

# With the helpers the engine runs from beside its program
# (`studio_assembly::effects::helper`): without `sandboxed-plugin` every
# third-party plug-in fails to load ("No such file or directory").
cargo build --profile "$PROFILE" -p session-app -p sandboxed-plugin -p clap-host --bin session --bin sandboxed-plugin --bin clap-scan
built="$ROOT/target/$PROFILE/session"
[ -x "$built" ] || { echo "ERROR: no binary at $built" >&2; exit 1; }

mkdir -p "$home" "$PREFIX/bin" "$PREFIX/share/applications"
# A new file, then a rename: a Session running from this folder keeps its own.
install -m 755 "$built" "$home/session.new" && mv -f "$home/session.new" "$home/session"
for helper in sandboxed-plugin clap-scan; do
    install -m 755 "$ROOT/target/$PROFILE/$helper" "$home/$helper.new" && mv -f "$home/$helper.new" "$home/$helper"
done
install -m 644 "$ROOT/apps/session/bundle/ios/Assets.xcassets/AppIcon.appiconset/icon-1024.png" "$home/session.png"

drivers="$(ls "${STUDIO_VK_ICD_DIR:-/nonexistent}"/*.json 2>/dev/null | paste -sd: || true)"
cat > "$home/run-session" <<EOF
#!/usr/bin/env bash
# Session $VERSION at $rev, with the window's libraries this checkout's dev shell named.
export LD_LIBRARY_PATH="${STUDIO_WINDOW_LIBRARY_PATH:-}\${LD_LIBRARY_PATH:+:\$LD_LIBRARY_PATH}"
export VK_ADD_DRIVER_FILES="$drivers\${VK_ADD_DRIVER_FILES:+:\$VK_ADD_DRIVER_FILES}"
exec "$home/session" "\$@"
EOF
chmod 755 "$home/run-session"
ln -sfn "$home/run-session" "$PREFIX/bin/session"

cat > "$PREFIX/share/applications/session.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Session
GenericName=Recording and arranging
Comment=Session: the setlists, the songs and the show's timeline
Exec=$PREFIX/bin/session %f
Icon=$home/session.png
Terminal=false
Categories=AudioVideo;Audio;Music;
StartupWMClass=session
EOF
command -v update-desktop-database >/dev/null && update-desktop-database -q "$PREFIX/share/applications" || true

echo "binary=$home/session"
echo "link=$PREFIX/bin/session"
echo "launcher=$PREFIX/share/applications/session.desktop"
