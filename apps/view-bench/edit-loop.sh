#!/usr/bin/env bash
# edit-loop.sh <package> <crate: view|model> <runs>
# A real one-line edit (a value flipped between two), then a timed warm build.
set -u
pkg=$1; which=$2; runs=$3; shift 3
case $which in
  view)  f=features/project/timeline/timeline-view/src/arrangement_view.rs; a='font-size:9px; \\$'; ;;
  model) f=features/project/timeline/timeline-view-model/src/drag.rs; a='pub const EDGE_PX: f64 = 6.0;'; ;;
esac
cargo build -p "$pkg" "$@" >/dev/null 2>&1
for n in $(seq 1 "$runs"); do
  if [ $which = view ]; then
    if grep -q 'padding-left:4px; font-size:9px;' $f; then sed -i '0,/padding-left:4px; font-size:9px;/s//padding-left:4px; font-size:10px;/' $f; else sed -i '0,/padding-left:4px; font-size:10px;/s//padding-left:4px; font-size:9px;/' $f; fi
  else
    if grep -q 'EDGE_PX: f64 = 6.0;' $f; then sed -i 's/EDGE_PX: f64 = 6.0;/EDGE_PX: f64 = 6.5;/' $f; else sed -i 's/EDGE_PX: f64 = 6.5;/EDGE_PX: f64 = 6.0;/' $f; fi
  fi
  s=$(date +%s.%N)
  out=$(cargo build -p "$pkg" "$@" 2>&1)
  e=$(date +%s.%N)
  printf "%s %s run %d: %.2f s, %d compiled (%s)\n" "$pkg" "$which" "$n" "$(echo "$e - $s" | bc)" "$(echo "$out" | grep -c '^\s*Compiling')" "$(echo "$out" | grep '^\s*Compiling' | awk '{print $2}' | tr '\n' ' ')"
done
git checkout -q -- "$f"
