#!/usr/bin/env bash
# A web bundle carries none of the factory's captures (amp and pedal models,
# cabinet sounds): they come with the desktop app (docs/signal/factory.md).
# Fails, naming them, when <folder> has a captures folder or a model file.
#
#   scripts/web-no-captures.sh <folder>
set -euo pipefail
folder="${1:?usage: web-no-captures.sh <folder>}"
[ -d "$folder" ] || { echo "ERROR: no folder $folder" >&2; exit 1; }
found="$(find "$folder" \( -type d -name captures \) -o \( -type f \( -iname '*.nam' -o -iname '*.nam.*' \) \))"
if [ -n "$found" ]; then
  printf '%s\n' "$found" >&2
  echo "ERROR: captures in the web bundle $folder" >&2
  exit 1
fi
echo "web: no captures in $folder"
