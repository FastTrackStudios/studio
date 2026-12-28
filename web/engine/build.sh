#!/usr/bin/env bash
# Build the web engine's wasm module into web/engine/dist/:
#   studio-web-engine.wasm  the engine (instantiated in the AudioWorklet)
#   *.js                    the worklet, the decoder worker, the page's API
#   far-sound.wasm          the loudspeaker of a song played on another computer (far-sound.js)
#   media-decoder.wasm      a compressed recording decoded a piece at a time (in the workers)
# Usage: web/engine/build.sh [--debug] [--module studio|decoder|far-sound]
# All by default; `--module` builds the one named.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
profile=release
modules=(studio decoder far-sound)
while [[ $# -gt 0 ]]; do
  case "$1" in
    --debug) profile=dev ;;
    --module) modules=("${2:?--module studio|decoder|far-sound}"); shift ;;
    *) echo "usage: build.sh [--debug] [--module studio|decoder|far-sound]" >&2; exit 2 ;;
  esac
  shift
done

# 1. architect, as pinned, made wasm-safe.
src="$(cd "$root" && cargo metadata --format-version 1 --offline 2>/dev/null \
  | python3 -c 'import json,sys,os; m=json.load(sys.stdin); print(next(os.path.dirname(os.path.dirname(p["manifest_path"])) for p in m["packages"] if p["name"]=="architect"))')"
out="$here/target/architect-wasm"
stamp="$(sha256sum "$here/architect-wasm.patch" | cut -c1-16)-$(basename "$(dirname "$src")")"
if [[ "$(cat "$out/.stamp" 2>/dev/null)" != "$stamp" ]]; then
  rm -rf "$out" && mkdir -p "$out"
  cp -r "$src/architect" "$src/architect-macros" "$out/"
  chmod -R u+w "$out"
  # Fields inherited from architect's workspace, written out.
  sed -i -e 's/^edition.workspace = true/edition = "2024"/' -e 's/^publish.workspace = true/publish = false/' \
         -e 's/^license.workspace = true/license = "MIT OR Apache-2.0"/' "$out"/*/Cargo.toml
  # Only what the engine uses: no dev-dependencies (they name architect's other crates).
  python3 - "$out"/*/Cargo.toml <<'PY'
import sys
for path in sys.argv[1:]:
    out, skip = [], False
    for line in open(path).read().splitlines():
        if line.startswith('['):
            skip = line.strip() in ('[dev-dependencies]', '[[test]]')
        if skip or line.startswith('architect-surface =') or line.startswith('surface = ['):
            continue
        out.append(line)
    open(path, 'w').write('\n'.join(out) + '\n')
PY
  (cd "$out" && patch -p1 --quiet < "$here/architect-wasm.patch")
  echo "$stamp" > "$out/.stamp"
fi

# 2. The modules.
cp -n "$root/Cargo.lock" "$here/Cargo.lock" 2>/dev/null || true
dir=release; [[ "$profile" == dev ]] && dir=debug
mkdir -p "$here/dist"
build() { # <package> <artifact> <into>
  (cd "$here" && cargo build --offline --target wasm32-unknown-unknown --profile "$profile" -p "$1")
  local wasm="$here/target/wasm32-unknown-unknown/$dir/$2.wasm" made="$here/target/$3.made"
  # Optimising takes minutes: only a module that changed.
  local now; now="$profile $(sha256sum "$wasm" | cut -c1-64)"
  [[ -f "$here/dist/$3" && "$(cat "$made" 2>/dev/null)" == "$now" ]] && return
  if [[ "$profile" == release ]] && command -v wasm-opt >/dev/null; then
    wasm-opt -O3 --strip-debug --strip-producers --enable-bulk-memory --enable-nontrapping-float-to-int \
      --enable-sign-ext --enable-mutable-globals "$wasm" -o "$here/dist/$3"
  else
    cp "$wasm" "$here/dist/$3"
  fi
  echo "$now" > "$made"
}
for module in "${modules[@]}"; do
  case "$module" in
    studio) build studio-web-engine-module studio_web_engine_module studio-web-engine.wasm ;;
    decoder) build media-decoder-module media_decoder_module media-decoder.wasm ;;
    far-sound) build far-sound-module far_sound_module far-sound.wasm ;;
    *) echo "no module $module: studio, decoder or far-sound" >&2; exit 2 ;;
  esac
done
cp "$here"/js/*.js "$here/dist/"
ls -l "$here/dist"
