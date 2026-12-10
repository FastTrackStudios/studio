#!/usr/bin/env bash
# One command, on airlock: build Studio (titled "Studio") and
# studio-connect-ableton from a ref of FastTrackStudios/studio, sign and
# notarize both, and copy them to voyager for the owner.
#
#   scripts/desktop/voyager-build.sh [<ref>]     # default: origin/rewrite
#
# Builds in its own worktree, BUILD_TREE (default
# /Volumes/build-disk/development/studio/voyager-build), checked out detached
# at <ref>, so this script and the tree it lives in never move. Writes:
#   $BUILD_TREE/target/desktop/Studio-<v>-macos-arm64.{dmg,zip}  (stapled .app)
#   $BUILD_TREE/target/desktop/studio-connect-ableton-macos.zip  (signed, notarized)
# and copies them to:
#   voyager:/Volumes/dev-drive/studio-builds/<short commit>/Studio.zip (+ COMMIT, SHA256SUMS)
#   voyager:~/Downloads/studio-connect-ableton-macos.zip
# falling back to cody@thebattleship:/run/media/Development/studio-builds/<short>/
# when voyager can't be reached. COPY=0 skips the copy; NOTARIZE=0 signs only.
#
# voyager is reached by its tailscale address (VOYAGER, default
# codywright@100.123.80.40): the `voyager` ssh alias on airlock is its LAN
# address, which airlock can't reach.
set -euo pipefail

main() {
    local here ref tree short commit out
    here="$(cd "$(dirname "$0")" && pwd)"
    ref="${1:-origin/rewrite}"
    tree="${BUILD_TREE:-/Volumes/build-disk/development/studio/voyager-build}"
    local voyager="${VOYAGER:-codywright@100.123.80.40}"
    local battleship="${BATTLESHIP:-cody@thebattleship}"
    local ssh_opts=(-o BatchMode=yes -o ConnectTimeout=15 -o StrictHostKeyChecking=accept-new)
    export KEYCHAIN="${KEYCHAIN:-fts-build.keychain}" KEYCHAIN_PW="${KEYCHAIN_PW:-fts-build}"
    export NOTARIZE="${NOTARIZE:-1}"

    [ -d /Volumes/build-disk ] || { echo "build-disk not mounted" >&2; exit 1; }
    local free_kb; free_kb="$(df -k /Volumes/build-disk | awk 'NR==2 {print $4}')"
    [ "$free_kb" -ge $((50 * 1024 * 1024)) ] || { echo "under 50 GB free on /Volumes/build-disk" >&2; exit 1; }

    # ── The tree at <ref> ───────────────────────────────────────────────────
    git -C "$here" fetch -q origin
    if [ ! -d "$tree" ]; then
        PREK_ALLOW_NO_CONFIG=1 git -C "$here" worktree add -q --detach "$tree" "$ref"
    else
        [ -z "$(git -C "$tree" status --porcelain --untracked-files=no)" ] || { echo "$tree has local changes" >&2; exit 1; }
        PREK_ALLOW_NO_CONFIG=1 git -C "$tree" checkout -q --detach "$ref"
    fi
    commit="$(git -C "$tree" rev-parse HEAD)"
    short="$(git -C "$tree" rev-parse --short=9 HEAD)"
    echo "=== building $ref at $commit in $tree ==="
    cd "$tree"
    mkdir -p target/desktop target/tmp
    out="$tree/target/desktop"

    # ── Studio, signed + notarized + stapled (dmg and zip) ─────────────────
    # The build tree's own `just bundle-macos` (`dx bundle`, configured in
    # apps/studio/Dioxus.toml; scripts/bundle/macos.sh).
    local desktop="$tree/scripts/desktop"
    [ -f "$tree/scripts/bundle/macos.sh" ] || { echo "$ref has no scripts/bundle/macos.sh (just bundle-macos)" >&2; exit 1; }
    OUT_DIR="$out" just bundle-macos
    local version zip
    version="$(awk '/^\[workspace.package\]/{p=1;next} /^\[/{p=0} p && /^version *=/{gsub(/[" ]/,"",$0); sub(/version=/,"",$0); print; exit}' Cargo.toml)"
    zip="$out/Studio-${VERSION:-$version}-macos-arm64.zip"
    [ -f "$zip" ] || { echo "no $zip" >&2; exit 1; }

    # ── studio-connect-ableton: arm64 (+ x86_64 when it builds), signed ─────
    local ableton="$tree/target/release-fast/studio-connect-ableton"
    devenv shell -- cargo build --profile release-fast -p studio-connect-ableton
    local stage; stage="$(mktemp -d)"
    if devenv shell -- cargo build --profile release-fast -p studio-connect-ableton --target x86_64-apple-darwin >/dev/null 2>&1; then
        lipo -create "$ableton" "$tree/target/x86_64-apple-darwin/release-fast/studio-connect-ableton" -output "$stage/studio-connect-ableton"
    else
        echo "(x86_64 didn't build: the connector is arm64 only)"
        cp "$ableton" "$stage/studio-connect-ableton"
    fi
    bash "$desktop/macos-libs.sh" guard "$stage/studio-connect-ableton"
    local sign_id
    security unlock-keychain -p "$KEYCHAIN_PW" "$KEYCHAIN"
    sign_id="$(security find-identity -v -p codesigning "$KEYCHAIN" | awk -F'"' '/Developer ID Application/ {print $2; exit}')"
    codesign --force --keychain "$KEYCHAIN" --timestamp --options runtime \
        --identifier app.fasttrackstudio.studio-connect-ableton --sign "$sign_id" "$stage/studio-connect-ableton"
    codesign --verify --strict "$stage/studio-connect-ableton"
    local azip="$out/studio-connect-ableton-macos.zip"
    rm -f "$azip"
    (cd "$stage" && ditto -c -k studio-connect-ableton "$azip")
    if [ "$NOTARIZE" = 1 ]; then
        # shellcheck disable=SC1091
        source "$HOME/.appstoreconnect/config.env"
        # A bare program can't be stapled: Gatekeeper checks its ticket online.
        xcrun notarytool submit "$azip" --key "$ASC_KEY_PATH" --key-id "$ASC_KEY_ID" --issuer "$ASC_ISSUER_ID" --wait \
            | tee "$stage/notary.log"
        grep -q 'status: Accepted' "$stage/notary.log" || { echo "connector notarization not Accepted" >&2; exit 1; }
    fi
    rm -rf "$stage"

    # ── Smoke: --version, one headless start ────────────────────────────────
    local check; check="$(mktemp -d)"
    ditto -x -k "$zip" "$check"
    OTEL_SDK_DISABLED=true RUST_LOG=error "$check/Studio.app/Contents/MacOS/studio" --version 2>&1 | head -2 || true
    OTEL_SDK_DISABLED=true RUST_LOG=error timeout 60 "$check/Studio.app/Contents/MacOS/studio" "$check/session" --headless 2>&1 \
        | grep -E '^(engine|Me):' || { echo "headless start failed" >&2; exit 1; }
    rm -rf "$check"

    # ── Hand-over ───────────────────────────────────────────────────────────
    printf '%s\n' "$commit" > "$out/COMMIT"
    (cd "$out" && shasum -a 256 "$(basename "$zip")" studio-connect-ableton-macos.zip > SHA256SUMS)
    if [ "${COPY:-1}" = 1 ]; then
        if ssh "${ssh_opts[@]}" "$voyager" "mkdir -p /Volumes/dev-drive/studio-builds/$short" ; then
            scp -q "${ssh_opts[@]}" "$zip" "$voyager:/Volumes/dev-drive/studio-builds/$short/Studio.zip"
            scp -q "${ssh_opts[@]}" "$out/COMMIT" "$out/SHA256SUMS" "$voyager:/Volumes/dev-drive/studio-builds/$short/"
            scp -q "${ssh_opts[@]}" "$azip" "$voyager:Downloads/studio-connect-ableton-macos.zip"
            echo "copied: $voyager:/Volumes/dev-drive/studio-builds/$short/Studio.zip and ~/Downloads/studio-connect-ableton-macos.zip"
        else
            echo "voyager unreachable: copying to $battleship:/run/media/Development/studio-builds/$short/" >&2
            ssh "${ssh_opts[@]}" "$battleship" "mkdir -p /run/media/Development/studio-builds/$short"
            scp -q "${ssh_opts[@]}" "$zip" "$battleship:/run/media/Development/studio-builds/$short/Studio.zip"
            scp -q "${ssh_opts[@]}" "$azip" "$out/COMMIT" "$out/SHA256SUMS" "$battleship:/run/media/Development/studio-builds/$short/"
        fi
    fi
    echo "=== done at $commit ==="
    echo "studio_zip=$zip"
    echo "ableton_zip=$azip"
    cat "$out/SHA256SUMS"
}

main "$@"
exit
