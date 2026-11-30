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
# The window's loader needs OpenSSL to build (OPENSSL_DIR, or the dev shell's
# once it carries it); `--people 2` opens a second person's window
studio path="" *args="":
    cargo run -p studio --features window -- {{path}} {{args}}

# The same, drawn off screen for two seconds, printing what it showed: no display, no OpenSSL
studio-headless path="" *args="":
    cargo run -p studio -- {{path}} --headless {{args}}
