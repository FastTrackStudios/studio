#!/usr/bin/env bash
# Signal's factory captures into apps/signal/factory/captures: the private
# FastTrackStudios/signal-factory-captures, cloned there (or brought up to
# date). Run before a Signal build bundles the factory library
# (scripts/bundle/macos.sh does for APP=signal). Needs read access to that
# repo; without it it says so, and the bundle fails its check
# (scripts/signal-factory-check.sh) unless SIGNAL_WITHOUT_CAPTURES=1.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEST="$ROOT/apps/signal/factory/captures"
REPO="${SIGNAL_FACTORY_CAPTURES_REPO:-https://github.com/FastTrackStudios/signal-factory-captures}"
TMP="$ROOT/target/signal-factory-captures"
if [ -d "$TMP/.git" ]; then
    git -C "$TMP" pull -q --ff-only || { echo "WARN: the factory captures weren't updated" >&2; }
else
    rm -rf "$TMP"
    git clone -q --depth 1 "$REPO" "$TMP" || { echo "WARN: no access to $REPO: the factory ships without its captures" >&2; exit 0; }
fi
rm -rf "$DEST"
mkdir -p "$(dirname "$DEST")"
cp -R "$TMP/captures" "$DEST"
echo "factory captures: $(find "$DEST" -type f | wc -l | tr -d ' ') files in $DEST"
