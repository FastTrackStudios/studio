#!/usr/bin/env bash
# Signal on this Linux desktop, from this checkout: `just install-signal`.
#
#   ~/.local/share/signal-linux/<rev>/signal         the program (PROFILE, default release-fast)
#                                    /signal-frame   its frame faces (build_signal_faces)
#                                    /factory        the factory library (presets, the Worship
#                                                    profile, the captures when this host can
#                                                    read their private repo)
#                                    /launch         sets the window's libraries, runs `signal`
#                                    /icon.png       Signal's icon
#                                    /gcroots        keeps the window libraries `launch` names
#   ~/.local/bin/signal              -> <rev>/launch
#   ~/.local/share/applications/app.fasttrackstudio.signal.desktop
#
# The program finds its faces and factory beside itself (signal-live-view's
# found_faces_dir, apps/signal/src/factory.rs). The window loads Wayland,
# xkbcommon, Vulkan and GL at run time, from the dev shell's
# STUDIO_WINDOW_LIBRARY_PATH (devenv.nix), as `just studio` does; `launch`
# keeps the store paths it had at install time.
#
# Builds and installs; it never stops a running Signal. An older <rev> stays
# where it is, so a running one keeps its files. Env: PROFILE;
# SIGNAL_WITHOUT_CAPTURES=1 on a host with no access to the captures.
set -euo pipefail
# shellcheck source=lib.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
enter_dev_shell "$@"
[ "$(uname -s)" = Linux ] || { echo "ERROR: install-signal is for Linux (a Mac: APP=signal just bundle-macos)" >&2; exit 1; }
load_ingest_key
cd "$ROOT"

PROFILE="${PROFILE:-release-fast}"
rev="$(git rev-parse --short=10 HEAD)"
git diff --quiet HEAD -- || rev="$rev-dirty"
share="${XDG_DATA_HOME:-$HOME/.local/share}"
dest="$share/signal-linux/$rev"
bin="$HOME/.local/bin"
: "${STUDIO_WINDOW_LIBRARY_PATH:?not in the dev shell: no library path for the window (devenv.nix)}"
echo "=== Signal $(app_version) ($rev), $PROFILE, into $dest ==="

cargo build --profile "$PROFILE" -p signal-app --bin signal
build_signal_faces
scripts/signal-factory-captures.sh

# Each file new beside the old, then moved in place: a reinstall of the same
# <rev> never leaves a half-written program behind.
mkdir -p "$dest"
tmp="$(mktemp -d "$dest/.install-XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
cp "target/$PROFILE/signal" "$tmp/signal"
cp -R target/bundle/signal-frame "$tmp/signal-frame"
cp -R apps/signal/factory "$tmp/factory"
scripts/signal-factory-check.sh "$tmp/factory"
cp apps/signal/bundle/ios/Assets.xcassets/AppIcon.appiconset/icon-1024.png "$tmp/icon.png"
vk="$(ls "${STUDIO_VK_ICD_DIR:-/nonexistent}"/*.json 2>/dev/null | paste -sd: || true)"
cat > "$tmp/launch" <<EOF
#!/bin/sh
# Signal $rev, with the window's libraries (scripts/bundle/install-signal-linux.sh).
LD_LIBRARY_PATH="$STUDIO_WINDOW_LIBRARY_PATH\${LD_LIBRARY_PATH:+:\$LD_LIBRARY_PATH}"
VK_ADD_DRIVER_FILES="$vk"
export LD_LIBRARY_PATH VK_ADD_DRIVER_FILES
exec "$dest/signal" "\$@"
EOF
chmod +x "$tmp/launch"
for part in signal signal-frame factory icon.png launch; do
    rm -rf "$dest/$part.old"
    [ ! -e "$dest/$part" ] || mv "$dest/$part" "$dest/$part.old"
    mv "$tmp/$part" "$dest/$part"
    rm -rf "$dest/$part.old"
done

# The store paths `launch` names outlive the dev shell: each a GC root
# here (made in place: nix's record of a root is its path).
rm -rf "$dest/gcroots"
mkdir -p "$dest/gcroots"
if command -v nix-store >/dev/null; then
    n=0
    for store in $(printf '%s\n' "$STUDIO_WINDOW_LIBRARY_PATH" "$vk" | tr ':' '\n' | grep -o '^/nix/store/[^/]*' | sort -u); do
        n=$((n + 1))
        nix-store --quiet --add-root "$dest/gcroots/$n" --realise "$store" >/dev/null
    done
fi

mkdir -p "$bin" "$share/applications"
ln -sfn "$dest/launch" "$bin/signal"
cat > "$share/applications/app.fasttrackstudio.signal.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Signal
GenericName=Live Rig
Comment=The rig, played alone or as the show's Signal device
Exec=$bin/signal
Icon=$dest/icon.png
Terminal=false
Categories=AudioVideo;Audio;Music;
Keywords=guitar;rig;amp;NAM;setlist;worship;
EOF
command -v update-desktop-database >/dev/null && update-desktop-database -q "$share/applications" || true

echo "signal=$dest/signal"
echo "faces: $(find "$dest/signal-frame" -type f | wc -l | tr -d ' ') files; factory captures: $(find "$dest/factory/captures" -type f 2>/dev/null | wc -l | tr -d ' ')"
echo "run: $bin/signal (or Signal in the app launcher)"
