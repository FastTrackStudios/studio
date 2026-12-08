#!/bin/sh
# Install Studio Link (a Live Control Surface) into the User Library:
#
#     sh install-studio-link.sh [host] [port]      (default 192.168.1.128 9000)
#
# Then in Live: Settings → Link, Tempo & MIDI → a free Control Surface slot →
# "Studio Link" (Input and Output: None). Live lists new scripts at launch:
# restart it first if it was open. An earlier install is kept beside it.
# The folder is Studio_Link (Live imports it by name, so no space; it shows
# an underscore as a space: "Studio Link").
set -eu
here=$(cd "$(dirname "$0")" && pwd)
scripts="$HOME/Music/Ableton/User Library/Remote Scripts"
target="$scripts/Studio_Link"
host=${1:-192.168.1.128}
port=${2:-9000}
mkdir -p "$scripts"
if [ -e "$target" ]; then
    # Out of Remote Scripts: Live would try to load a copy kept there.
    kept="$HOME/Music/Ableton/User Library/Studio Link backups/before $(date +%Y%m%d-%H%M%S)"
    mkdir -p "$(dirname "$kept")"
    mv "$target" "$kept"
    echo "kept the earlier install: $kept"
fi
mkdir "$target"
for file in __init__.py studio_link.py osc.py config.py; do
    cp "$here/Studio_Link/$file" "$target/$file"
done
# Where Studio is.
sed -i '' "s/^HOST = .*/HOST = \"$host\"/; s/^PORT = .*/PORT = $port/" "$target/config.py"
echo "installed: $target (to $host:$port)"
echo "now: Live → Settings → Link, Tempo & MIDI → a free Control Surface slot → Studio Link"
