#!/usr/bin/env bash
# Signal's factory Worship rig beside the browser rig (docs/web.md, "Signal"):
# <out>/factory/profiles/Worship.json and each capture and IR it names, from
# apps/signal/factory (the captures: scripts/signal-factory-captures.sh, the
# private FastTrackStudios/signal-factory-captures, as the macOS app bundles
# them). Without the captures it copies the profile alone and says so: the
# page plays the rig with its amps passing the guitar through.
#
#   apps/signal/web-assembly/scripts/factory-into.sh <out>
set -euo pipefail
here="$(cd "$(dirname "$0")/../../../.." && pwd)"
factory="$here/apps/signal/factory"
out="${1:?usage: factory-into.sh <out>}/factory"
rm -rf "$out"
mkdir -p "$out/profiles"
cp "$factory/profiles/Worship.json" "$out/profiles/"
if [ ! -d "$factory/captures" ]; then
  bash "$here/scripts/signal-factory-captures.sh" || true
fi
if [ ! -d "$factory/captures" ]; then
  echo "WARN: no factory captures: the web rig's amps pass the guitar through" >&2
  exit 0
fi
count=0
while IFS= read -r name; do
  mkdir -p "$out/captures/$(dirname "$name")"
  cp "$factory/captures/$name" "$out/captures/$name"
  count=$((count + 1))
done < <(grep -o '"{captures}/[^"]*"' "$factory/profiles/Worship.json" | sed 's|^"{captures}/||; s|"$||' | sort -u)
echo "factory: Worship and its $count captures in $out"
