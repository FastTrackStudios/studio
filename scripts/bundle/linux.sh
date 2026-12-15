#!/usr/bin/env bash
# Studio for Linux: `dx bundle` (apps/studio/Dioxus.toml) makes the AppImage
# and the .deb; this builds the visualizer-3d sidecar and the plug-in hosting's
# helpers first and names the outputs. `just bundle-linux`.
#
#   -> target/desktop/Studio-<version>-linux-<arch>.AppImage
#      target/desktop/Studio-<version>-linux-<arch>.deb
#
# The AppImage needs linuxdeploy in dx's tools folder: a dx built with
# `no-downloads` (nix's) won't fetch it, so this does, from where dx would.
# Env: PROFILE (default release-fast), OUT_DIR (default
# target/desktop), PACKAGES (default "appimage deb").
set -euo pipefail
# shellcheck source=lib.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
enter_dev_shell "$@"
load_ingest_key
cd "$ROOT"

arch="$(uname -m)"
triple="$arch-unknown-linux-gnu"
VERSION="$(app_version)"
PROFILE="${PROFILE:-release-fast}"
OUT_DIR="${OUT_DIR:-$ROOT/target/desktop}"
PACKAGES="${PACKAGES:-appimage deb}"
dx="$(find_dx)"
mkdir -p "$OUT_DIR"
echo "=== Studio $VERSION for Linux ($triple), $PROFILE: $PACKAGES, $dx ==="

build_visualizer_3d "$PROFILE" "$triple"
build_plugin_helpers "$PROFILE" "$triple"
case " $PACKAGES " in
    *" appimage "*)
        tools="${DX_HOME:-${XDG_DATA_HOME:-$HOME/.local/share}/.dx}/tools"
        linuxdeploy="$tools/linuxdeploy-$arch.AppImage"
        if [ ! -x "$linuxdeploy" ]; then
            mkdir -p "$tools"
            curl -fsSL -o "$linuxdeploy.part" "https://github.com/tauri-apps/binary-releases/releases/download/linuxdeploy/linuxdeploy-$arch.AppImage"
            chmod +x "$linuxdeploy.part" && mv "$linuxdeploy.part" "$linuxdeploy"
        fi
        ;;
esac
types=()
for package in $PACKAGES; do types+=(--package-types "$package"); done
# The dev shell's SOURCE_DATE_EPOCH makes linuxdeploy's mksquashfs refuse
# the timestamps it is given.
(cd apps/studio && env -u SOURCE_DATE_EPOCH DX_NO_RUSTC_WRAPPER=1 "$dx" bundle --platform linux --renderer native \
    --target "$triple" --profile "$PROFILE" "${types[@]}")

made="$ROOT/target/dx/studio/bundle/linux"
for package in $PACKAGES; do
    case "$package" in
        appimage) ext=AppImage ;;
        *) ext="$package" ;;
    esac
    found="$(find "$made" -name "*.$ext" -type f | head -1)"
    [ -n "$found" ] || { echo "ERROR: dx made no .$ext under $made" >&2; exit 1; }
    out="$OUT_DIR/Studio-$VERSION-linux-$arch.$ext"
    cp "$found" "$out"
    echo "$package=$out"
done
