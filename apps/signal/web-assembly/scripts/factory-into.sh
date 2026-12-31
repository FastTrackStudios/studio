#!/usr/bin/env bash
# Signal's factory Worship rig beside the browser rig (docs/web.md, "Signal"):
# <out>/factory/profiles/Worship.json, from apps/signal/factory. The captures
# it names come with the desktop app alone: on the web their blocks say so and
# pass the sound through.
#
#   apps/signal/web-assembly/scripts/factory-into.sh <out>
set -euo pipefail
here="$(cd "$(dirname "$0")/../../../.." && pwd)"
out="${1:?usage: factory-into.sh <out>}/factory"
rm -rf "$out"
mkdir -p "$out/profiles"
cp "$here/apps/signal/factory/profiles/Worship.json" "$out/profiles/"
bash "$here/scripts/web-no-captures.sh" "$out"
