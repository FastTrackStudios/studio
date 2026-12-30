#!/usr/bin/env bash
# Generate two short diagnostic signals locally, never open a user's render.
set -eu
out=$(mktemp -d "${1:?pass an existing local fixture folder}/signals.XXXXXX")
for mix in 0 1; do
  ffmpeg -nostdin -v error -f lavfi -i "sine=frequency=$((220+110*mix)):sample_rate=48000:duration=4" -c:a pcm_s24le "$out/$mix.wav"
  ffmpeg -nostdin -v error -i "$out/$mix.wav" -c:a libmp3lame -b:a 256k "$out/$mix.mp3"
done
echo "$out"
