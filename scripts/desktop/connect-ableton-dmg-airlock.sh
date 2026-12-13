#!/usr/bin/env bash
# From battleship: build Studio-Connect-Ableton.dmg on airlock (signed with the
# Developer ID, notarized, stapled) at a pushed commit, check it with Gatekeeper,
# and put a copy on voyager's Desktop for AirDrop.
#
#   scripts/desktop/connect-ableton-dmg-airlock.sh [<commit>]    # default: HEAD (must be pushed)
#
# airlock builds ONE macOS bundle at a time, so this takes the same lock as
# /Volumes/build-disk/development/bin/studio-bundle (lockf on
# <studio-build>/target/.build.lock, released by the OS when it ends) and waits
# behind whatever builds there; it also waits while any other dx bundle,
# macos.sh, ios.sh or xcodebuild runs. It builds in the persistent checkout
# (wt/studio-build) at the commit, like studio-bundle, and puts the checkout
# back on the commit it found. It kills nothing and makes no worktree.
#
# Leaves, on airlock: /Volumes/build-disk/development/artifacts/studio-connect-ableton/<commit9>/Studio-Connect-Ableton.dmg
# and on voyager: ~/Desktop/Studio-Connect-Ableton.dmg (COPY=0 skips it).
# NOTARIZE=0 signs only (not distributable).
set -euo pipefail

AIRLOCK="${AIRLOCK:-rat@airlock}"
VOYAGER="${VOYAGER:-codywright@100.123.80.40}" # by tailscale: airlock can't reach the LAN alias
B=/Volumes/build-disk/development/wt/studio-build
SHA="$(git rev-parse "${1:-HEAD}^{commit}")"
git fetch -q origin
git branch -r --contains "$SHA" | grep -q . || { echo "$SHA is not on origin: push it first" >&2; exit 1; }
SSH=(ssh -o BatchMode=yes -o ConnectTimeout=15)

# The part that runs on airlock, inside the lock.
INNER="$B/target/tmp/connect-ableton-dmg-inner.sh"
"${SSH[@]}" "$AIRLOCK" "mkdir -p '$B/target/tmp' && cat > '$INNER'" <<'INNER_SCRIPT'
set -euo pipefail
B=/Volumes/build-disk/development/wt/studio-build
export PATH="/run/current-system/sw/bin:/opt/homebrew/bin:/usr/local/bin:$HOME/.nix-profile/bin:/nix/var/nix/profiles/default/bin:$PATH"
export PREK_ALLOW_NO_CONFIG=1
die() { echo "connect-ableton-dmg: ERROR: $*" >&2; exit 1; }
echo "pid=$$ APP=connect-ableton-dmg SHA=${SHA:0:12} since=$(date '+%H:%M:%S')" > "$B/target/.build.lock.owner"
while out="$(pgrep -fl -- '^(/[^ ]*/)?bash [^ ]*scripts/bundle/(macos|ios|linux)\.sh' 2>/dev/null; pgrep -fl -- '/dx bundle ' 2>/dev/null; pgrep -l -x xcodebuild 2>/dev/null)"; [ -n "$out" ]; do
    echo "connect-ableton-dmg: another bundle is running, waiting:"; echo "$out" | cut -c1-140
    sleep 15
done
cd "$B"
[ -z "$(git status --porcelain --untracked-files=no)" ] || { git status --porcelain | head -5 >&2; die "the checkout has local changes"; }
PREV="$(git rev-parse HEAD)"
trap 'git -C "$B" checkout -q --detach "$PREV" || echo "connect-ableton-dmg: could not put the checkout back on $PREV" >&2' EXIT
git cat-file -e "$SHA^{commit}" 2>/dev/null || git fetch -q origin "$SHA" 2>/dev/null || git fetch -q origin
git cat-file -e "$SHA^{commit}" 2>/dev/null || die "commit $SHA is not on origin"
git checkout -q --detach "$SHA"
[ "$(git rev-parse HEAD)" = "$SHA" ] || die "HEAD is not $SHA"
unset RUSTFLAGS CARGO_TARGET_DIR CARGO_ENCODED_RUSTFLAGS CARGO_INCREMENTAL RUSTC_WRAPPER RUSTC_WORKSPACE_WRAPPER CARGO_BUILD_RUSTC_WRAPPER FTS_OTLP_INGEST_KEY
export NOTARIZE KEYCHAIN_PW="${KEYCHAIN_PW:-fts-build}"
mkdir -p target/studio-connect-ableton
rm -f target/studio-connect-ableton/Studio-Connect-Ableton.dmg
echo "=== building at $SHA ($(git log -1 --format=%s | cut -c1-70)) ==="
timeout 3600 devenv --quiet shell -- /opt/homebrew/bin/just studio-connect-ableton-dmg
DMG="$B/target/studio-connect-ableton/Studio-Connect-Ableton.dmg"
[ -f "$DMG" ] || die "no $DMG"
KEEP="/Volumes/build-disk/development/artifacts/studio-connect-ableton/${SHA:0:9}"
mkdir -p "$KEEP"
cp "$DMG" "$KEEP/Studio-Connect-Ableton.dmg"
echo "=== verify ($KEEP/Studio-Connect-Ableton.dmg) ==="
spctl -a -vv -t install "$KEEP/Studio-Connect-Ableton.dmg" 2>&1
xcrun stapler validate "$KEEP/Studio-Connect-Ableton.dmg" 2>&1
lipo -archs "$B/target/studio-connect-ableton/studio-connect-ableton"
shasum -a 256 "$KEEP/Studio-Connect-Ableton.dmg" | tee "$KEEP/SHA256SUMS"
printf '%s\n' "$SHA" > "$KEEP/COMMIT"
INNER_SCRIPT

echo "=== airlock: waiting for the build lock, then building $SHA ==="
"${SSH[@]}" -o ServerAliveInterval=30 "$AIRLOCK" "SHA=$SHA NOTARIZE=${NOTARIZE:-1} lockf -k '$B/target/.build.lock' bash '$INNER'"

KEEP="/Volumes/build-disk/development/artifacts/studio-connect-ableton/${SHA:0:9}"
if [ "${COPY:-1}" = 1 ]; then
    "${SSH[@]}" "$AIRLOCK" "scp -o BatchMode=yes -o ConnectTimeout=15 '$KEEP/Studio-Connect-Ableton.dmg' '$VOYAGER:Desktop/Studio-Connect-Ableton.dmg'"
    sum="$("${SSH[@]}" "$VOYAGER" "shasum -a 256 ~/Desktop/Studio-Connect-Ableton.dmg" | cut -d' ' -f1)"
    want="$("${SSH[@]}" "$AIRLOCK" "cut -d' ' -f1 '$KEEP/SHA256SUMS'")"
    [ "$sum" = "$want" ] && echo "voyager:~/Desktop/Studio-Connect-Ableton.dmg sha256=$sum MATCH" || { echo "voyager's copy differs ($sum vs $want)" >&2; exit 1; }
fi
echo "airlock: $KEEP/Studio-Connect-Ableton.dmg"
