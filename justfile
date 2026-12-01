# Studio (the rewrite): every command you need. Run `just` to list them.
# The devenv shell (direnv, or `devenv shell`) gives the toolchain, mold and kache.

default:
    @just --list --unsorted

# Every test (seconds once built)
test:
    cargo test --workspace

# Clippy for every target, warnings as errors, and the crate layout rules
check:
    cargo clippy --workspace --all-targets -- -D warnings
    cargo xtask layout

# Formatting, as CI checks it
fmt:
    cargo fmt --all -- --check

# What CI runs, in its order
ci: fmt check test

# Add a crate: `just new contract tempo-map project/tempo`, `just new impl transport-engine project/transport`
new kind name feature="":
    cargo xtask new {{kind}} {{name}} {{feature}}

# How many crates recompile when each crate is edited, widest first
rebuilds:
    cargo xtask layout --rebuilds

# Run the engine. It exports to the collector on :4318 (OTEL_SDK_DISABLED=true to stop it)
engine:
    cargo run --bin engine

# Null every reference session against the old engine's render, and print the table (needs the renders: thebattleship)
reference:
    cargo test --workspace --test reference -- --ignored --nocapture

# The app on a session folder (made if it isn't there) or a .rpp, in a window.
# `--people 2` opens a second person's window. Built first, then run with the
# libraries the window loads (devenv.nix), so cargo never sees them
studio path="" *args="":
    cargo build -p studio
    LD_LIBRARY_PATH="${STUDIO_WINDOW_LIBRARY_PATH:-}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
    VK_ADD_DRIVER_FILES="$(ls "${STUDIO_VK_ICD_DIR:-/nonexistent}"/*.json 2>/dev/null | paste -sd:)" \
    target/debug/studio {{path}} {{args}}

# The same, drawn off screen for two seconds, printing what it showed: no display, no window build
studio-headless path="" *args="":
    cargo run -p studio --no-default-features -- {{path}} --headless {{args}}

# Every package's tests, run on its own, written to TESTS.md (`-- --only a,b` reruns a few)
tests-md *args:
    python3 scripts/tests-md.py {{args}}

# Check every package on its own (a feature another package switches on doesn't count)
each-alone *args:
    python3 scripts/tests-md.py --each-alone {{args}}
