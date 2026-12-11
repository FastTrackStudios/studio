#!/usr/bin/env bash
# edit-loop.sh <package> <crate: view|model|signal|signal-model|midi|midi-model> <runs>
# A real one-line edit (a value flipped between two), then a timed warm build.
set -u
pkg=$1; which=$2; runs=$3; shift 3
case $which in
  view)  f=features/project/timeline/timeline-view/src/arrangement_view.rs; a='font-size:9px; \\$'; ;;
  model) f=features/project/timeline/timeline-view-model/src/drag.rs; a='pub const EDGE_PX: f64 = 6.0;'; ;;
  signal) f=features/signal/chain/signal-view/src/lib.rs ;;
  signal-model) f=features/signal/chain/signal-view-model/src/edit.rs ;;
  midi) f=features/items/midi/midi-editor-view/src/view.rs ;;
  midi-model) f=features/items/midi/midi-editor-view/src/model/gesture.rs ;;
esac
# A clock with fractions of a second on macOS and Linux both (BSD date has no %N).
now() { perl -MTime::HiRes=time -e 'printf "%.3f", time'; }
cargo build -p "$pkg" "$@" >/dev/null 2>&1
for n in $(seq 1 "$runs"); do
  # The signal cases flip a value with perl, which edits in place the same
  # way on macOS and Linux (GNU sed's `-i` and `0,/re/` aren't BSD sed's).
  if [ $which = signal ]; then
    perl -0pi -e 's/width:220px; flex:0 0 220px;/width:221px; flex:0 0 221px;/ or s/width:221px; flex:0 0 221px;/width:220px; flex:0 0 220px;/' $f
  elif [ $which = signal-model ]; then
    perl -0pi -e 's/name: name.into\(\), \.\.Layer::default\(\)/name: name.into(), gain_db: 0.0, ..Layer::default()/ or s/name: name.into\(\), gain_db: 0.0, \.\.Layer::default\(\)/name: name.into(), ..Layer::default()/' $f
  elif [ $which = midi ]; then
    # A tool bar button's padding (the editor is painted from the pack's
    # pages: what's left in view.rs is binding and layout).
    perl -0pi -e 's/as f64 \* 6\.2 \+ 14\.0;/as f64 * 6.2 + 15.0;/ or s/as f64 \* 6\.2 \+ 15\.0;/as f64 * 6.2 + 14.0;/' $f
  elif [ $which = midi-model ]; then
    perl -0pi -e 's/pub const EDGE_PX: f64 = 5.0;/pub const EDGE_PX: f64 = 5.5;/ or s/pub const EDGE_PX: f64 = 5.5;/pub const EDGE_PX: f64 = 5.0;/' $f
  elif [ $which = view ]; then
    if grep -q 'padding-left:4px; font-size:9px;' $f; then sed -i '0,/padding-left:4px; font-size:9px;/s//padding-left:4px; font-size:10px;/' $f; else sed -i '0,/padding-left:4px; font-size:10px;/s//padding-left:4px; font-size:9px;/' $f; fi
  else
    if grep -q 'EDGE_PX: f64 = 6.0;' $f; then sed -i 's/EDGE_PX: f64 = 6.0;/EDGE_PX: f64 = 6.5;/' $f; else sed -i 's/EDGE_PX: f64 = 6.5;/EDGE_PX: f64 = 6.0;/' $f; fi
  fi
  s=$(now)
  out=$(cargo build -p "$pkg" "$@" 2>&1)
  e=$(now)
  printf "%s %s run %d: %.2f s, %d compiled (%s)\n" "$pkg" "$which" "$n" "$(echo "$e - $s" | bc)" "$(echo "$out" | grep -c '^\s*Compiling')" "$(echo "$out" | grep '^\s*Compiling' | awk '{print $2}' | tr '\n' ' ')"
done
git checkout -q -- "$f"
