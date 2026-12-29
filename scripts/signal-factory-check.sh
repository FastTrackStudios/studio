#!/usr/bin/env bash
# Whether a bundled Signal has every file its factory library names: each
# `{captures}/<amp or pedal>/<file>` in the presets and profiles of <factory>
# is a file of <factory>/captures. One that isn't would play without its amp
# or pedal, so the bundle isn't made: it says which, and fails. (That the
# built-in rigs name nothing else is a test's: apps/signal/src/factory.rs.)
#
#   scripts/signal-factory-check.sh <factory>
#
# Env: SIGNAL_WITHOUT_CAPTURES=1 says so and passes: a build of one's own with
# no access to the captures (scripts/signal-factory-captures.sh).
set -euo pipefail
factory="${1:?usage: signal-factory-check.sh <factory>}"
[ -d "$factory/profiles" ] || { echo "ERROR: no factory library at $factory" >&2; exit 1; }
count=0
missing=0
while IFS= read -r name; do
    count=$((count + 1))
    [ ! -f "$factory/captures/$name" ] || continue
    missing=$((missing + 1))
    echo "missing: $name" >&2
done < <(grep -rhoE '\{captures\}/[^"\\]+' "$factory" --include='*.json' | sed 's|^{captures}/||' | sort -u)
[ "$count" -gt 0 ] || { echo "ERROR: $factory names no captures: not Signal's factory library" >&2; exit 1; }
if [ "$missing" -gt 0 ]; then
    if [ "${SIGNAL_WITHOUT_CAPTURES:-0}" = 1 ]; then
        echo "WARN: $missing of the $count files the factory names aren't in the bundle (SIGNAL_WITHOUT_CAPTURES=1)" >&2
        exit 0
    fi
    echo "ERROR: $missing of the $count files the factory names aren't in the bundle" >&2
    exit 1
fi
echo "factory: its $count captures are in the bundle"
