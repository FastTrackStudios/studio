#!/usr/bin/env bash
# The recital as a Studio library (Songs/, Setlists/) made from the Drive
# vault, for Ignition's show checks (apps/ignition/tests/*.rs read it through
# IGNITION_RECITAL). Nothing in the vault is written: sessions, sidecars and
# Media are copied (reflinked where the disk can, so 17 GB of Media costs
# nothing on btrfs).
#
#   scripts/ignition/recital-library.sh <vault recital-songs> <songs+setlist library> <out>
#
#   <vault>    /run/media/Development/vaults/studio-demo/recital-songs: one folder
#              a song (<Song> - <Artist>.session, Ignition/Recital 2026.ignition, Media/)
#   <library>  a library with the recital's .song files and its setlist (ids,
#              titles, lengths, colours: what Voyager's
#              /Volumes/dev-drive/studio-data/recital has), e.g. a copy of it
#   <out>      made fresh: <out>/Songs/<Title>/<Title>.session (the vault's, with
#              its `light-show "Recital 2026"`), <Title>.song, Ignition/, Media/;
#              <out>/Setlists/ as the library's
#
# One line a song on stdout; `MEDIA=0` copies no Media (the show checks that
# follow Ableton play no audio).
set -euo pipefail
vault="${1:?vault recital-songs folder}"
library="${2:?a library with the recital .song files and setlist}"
out="${3:?the library to make}"
[ -d "$vault" ] && [ -d "$library/Songs" ] && [ -d "$library/Setlists" ] || { echo "no $vault or $library/{Songs,Setlists}" >&2; exit 1; }
case "$(realpath -m "$out")" in "$(realpath "$vault")"*) echo "refusing to write inside the vault" >&2; exit 1 ;; esac

# Vault folder → the library's song title.
songs=(
    "7-nation-army|Seven Nation Army"
    "berenstein|Berenstein"
    "better-strangers|Better Strangers"
    "cinematic-intro|DTLA Cinematic Intro"
    "drive-to-la|Drive To LA"
    "figure-it-out|Figure It Out"
    "fire|Fire"
    "for-you|For You"
    "heart-isnt-ready|Heart Isn't Ready"
    "hey|Hey!"
    "know-me|Know Me (Extended)"
    "no-one-knows|No One Knows"
    "not-too-much-longer|Not Too Much Longer (Live)"
    "out-of-the-black|Out Of The Black"
    "sad-but-true|Sad But True"
    "shes-american|She's American"
    "sleeptalker|Sleeptalker"
    "worst-part-of-you|WORST PART OF YOU"
)

rm -rf "$out"
mkdir -p "$out/Songs" "$out/Setlists"
cp "$library/Setlists/"* "$out/Setlists/"
for pair in "${songs[@]}"; do
    folder="${pair%%|*}" title="${pair#*|}"
    from="$vault/$folder" to="$out/Songs/$title"
    session="$(find "$from" -maxdepth 1 -name '*.session' | head -1)"
    [ -n "$session" ] || { echo "$folder: no session in the vault" >&2; exit 1; }
    [ -f "$library/Songs/$title/$title.song" ] || { echo "$title: no .song in $library" >&2; exit 1; }
    mkdir -p "$to/Ignition"
    cp --reflink=auto "$session" "$to/$title.session"
    cp "$library/Songs/$title/$title.song" "$to/"
    cp --reflink=auto "$from/Ignition/"*.ignition "$to/Ignition/"
    if [ "${MEDIA:-1}" = 1 ] && [ -d "$from/Media" ]; then cp -r --reflink=auto "$from/Media" "$to/Media"; fi
    show="$(grep -m1 -o '^light-show "[^"]*"' "$to/$title.session" || echo 'light-show none')"
    echo "$title: $show, $(ls "$to/Ignition" | tr '\n' ' ')"
done
