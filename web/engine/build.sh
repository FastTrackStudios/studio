#!/usr/bin/env bash
# Build the web engine's wasm module into web/engine/dist/:
#   studio-web-engine.wasm  the engine (instantiated in the AudioWorklet)
#   *.js                    the worklet, the decoder worker, the page's API
#   keyflow-web-engine.wasm Keyflow's sound (with `--module keyflow`; apps/keyflow/web-engine-assembly)
# Usage: web/engine/build.sh [--debug] [--module studio|keyflow]
# One module a time: Studio's by default, so its recipes are as they were.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
profile=release
module=studio
while [[ $# -gt 0 ]]; do
  case "$1" in
    --debug) profile=dev ;;
    --module) module="${2:?--module studio|keyflow}"; shift ;;
    *) echo "usage: build.sh [--debug] [--module studio|keyflow]" >&2; exit 2 ;;
  esac
  shift
done
case "$module" in
  studio) package=studio-web-engine-module; artifact=studio_web_engine_module; into=studio-web-engine.wasm ;;
  keyflow) package=keyflow-web-engine-module; artifact=keyflow_web_engine_module; into=keyflow-web-engine.wasm ;;
  *) echo "no module $module: studio or keyflow" >&2; exit 2 ;;
esac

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

# 2. The module.
cp -n "$root/Cargo.lock" "$here/Cargo.lock" 2>/dev/null || true
(cd "$here" && cargo build --offline --target wasm32-unknown-unknown --profile "$profile" -p "$package")
dir=release; [[ "$profile" == dev ]] && dir=debug
mkdir -p "$here/dist"
wasm="$here/target/wasm32-unknown-unknown/$dir/$artifact.wasm"
if [[ "$profile" == release ]] && command -v wasm-opt >/dev/null; then
  wasm-opt -O3 --strip-debug --strip-producers --enable-bulk-memory --enable-nontrapping-float-to-int \
    --enable-sign-ext --enable-mutable-globals "$wasm" -o "$here/dist/$into"
else
  cp "$wasm" "$here/dist/$into"
fi
cp "$here"/js/*.js "$here/dist/"
ls -l "$here/dist"
