#!/usr/bin/env bash
# Write ../schema-1, ../schema-2 and ../schema-3 again:
#   older-writer/write.sh <a clone of FastTrackStudios/session with every branch>
# Each project document is written by that generation's own `doc.rs` and
# `model.rs`, and put in the song store `../one-file` holds, in place of
# the document there.
set -euo pipefail
clone=${1:?usage: write.sh <clone of FastTrackStudios/session>}
cd "$(dirname "$0")"
declare -A last=(
  [1]=21680171b796ddf5173c5cde12f44a7d10c18cd8
  [2]=ab67d02de39ccff139c7a69700d165990c0a9c23
  [3]=e453a0e884e43a8d1f900bf118a99d728f4c36e9
)
for schema in 1 2 3; do
  into=src/schema_$schema
  mkdir -p "$into"
  printf '#![allow(dead_code, unused_imports)]\npub mod doc;\npub mod model;\n' > "$into/mod.rs"
  for file in doc model; do
    git -C "$clone" show "${last[$schema]}:crates/session/sync/src/$file.rs" \
      | sed 's/crate::model/super::model/' > "$into/$file.rs"
  done
done
cargo run --quiet -- target/documents
for schema in 1 2 3; do
  folder="../schema-$schema/Small Song"
  mkdir -p "$folder"
  zstd -q -f "target/documents/schema-$schema.loro" -o "target/documents/schema-$schema.zst"
  python3 - "../one-file/Small Song/Small Song.session" "$folder/Small Song.session" "target/documents/schema-$schema.zst" <<'PY'
import shutil, sqlite3, sys
store, song, document = sys.argv[1:]
shutil.copyfile(store, song)
at = sqlite3.connect(song)
at.execute("update updates set data = ? where branch = 'main'", (open(document, "rb").read(),))
# From before a song's session had a part of its own.
at.execute("delete from part_snapshots")
at.commit()
at.execute("vacuum")
at.close()
PY
done
