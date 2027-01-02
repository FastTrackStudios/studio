# Studio (the rewrite): every command you need. Run `just` to list them.
# The devenv shell (direnv, or `devenv shell`) gives the toolchain, mold and kache.
#
# MERGING A PULL REQUEST: `just pr-merge <n>`. Not `gh pr merge` by hand.
#   It runs the fast checks on this machine (fmt, `cargo check --workspace --all-targets`, clippy on the
#   affected packages, the layout gate, Cargo.lock's budget, the gates' own tests), posts each as a commit status on the PR's head (`local/fmt` …
#   `local/ci-pr`) and one comment with the table, and only if every step passed squash-merges
#   (admin, pinned to that commit) and cancels the PR's GitHub CI runs. No tests, no rt-check: the
#   compile is the check. `just pr-verify <n>` is the same without the merge; `just pr-verify-full <n>`
#   adds the tests and rt-check, for before a release. docs/agents/local-ci.md has the rest.

default:
    @just --list --unsorted

# Every test (seconds once built), each in its own process under cargo-nextest: one that
# runs past .config/nextest.toml's timeout is killed and red. Then the doc tests (nextest has none).
# `SEED=<n> just test <filter>` re-runs one case of a deterministic test; `ITERATIONS=<n>` tries more.
test *filter:
    cargo nextest run --workspace {{filter}}
    cargo test --workspace --doc

# The opt-in whole-app tests: every app crate's one `tests/integration.rs`, each test
# `#[ignore = "integration: …"]` (the style guide's testing page). On request and before a release.
# Signal's faces gallery is ignored there too, but it writes docs/: `just signal-faces-gallery`.
test-integration *filter:
    cargo nextest run --workspace --run-ignored ignored-only -E 'binary(integration) & not test(=blocks::gallery::draw_the_gallery)' {{filter}}

# The first-run journeys (docs/onboarding/): Session's live tracks, Signal's guitar rig,
# Ignition's light show, and Keyflow's rehearsal charts and band member (apps/keyflow, run once
# it is a crate), each from a fresh data folder to done.
# Each prints `journey <name>: <n> steps, <t> s (budget …); todo: …`, so a red run is also
# the list of what's left to build.
test-onboarding:
    cargo nextest run --workspace --run-ignored ignored-only --no-fail-fast --no-capture -E 'binary(integration) & test(/^onboarding::/)'

# Clippy for every target, warnings as errors, the crate layout rules, and the real-time proof (rt-check)
check:
    cargo clippy --workspace --all-targets -- -D warnings
    cargo xtask layout
    python3 -I scripts/rt-check.py

# Every real-time path never allocates or frees, in a debug build: each test that counts the
# allocator while the audio thread runs and the control side changes things (a test whose name
# holds `alloc`, found by reading the sources: scripts/rt-check.py). `just rt-check --list` names
# them and the cargo runs. A failure names the test and the line of its guard; RUST_BACKTRACE=1
rt-check *args:
    python3 -I scripts/rt-check.py {{args}}

# Formatting, as CI checks it
fmt:
    cargo fmt --all -- --check

# What CI runs, in its order
ci: fmt check test test-gated

# What a pull request's `PR checks` runs (.github/workflows/ci.yml): every target compiles,
# the layout is no worse than layout-baseline.txt, the fast set's tests pass (known failures
# in scripts/known-failures.txt are reported, not red; a test binary over 10 minutes is killed and red),
# and no real-time path allocates (rt-check).
# `just ci` is the whole, stricter one
ci-pr:
    cargo check --workspace --all-targets --locked
    python3 -I scripts/layout-gate.py
    python3 -I scripts/lockfile-budget.py
    python3 -I scripts/ci-tests.py --fast
    python3 -I scripts/rt-check.py
    python3 -I -m unittest discover scripts -p 'test_*.py'

# A commit status per step (`local/fmt` … `local/scripts`, then `local/ci-pr`) on the head commit, and one comment with the table.
# `--only fmt,check` runs just those and posts nothing; `--no-post` posts nothing. Merges nothing.
# Run pull request <n>'s fast checks here (fmt, check, clippy, layout, lockfile, scripts) and post the result to it
pr-verify n *args:
    python3 -I scripts/pr-verify.py {{n}} {{args}}

# Squash-merges only if every step passed (admin, pinned to the checked commit), then cancels its GitHub CI runs.
# `pr-verify`, then merge: how every agent merges (docs/agents/local-ci.md)
pr-merge n *args:
    python3 -I scripts/pr-verify.py --merge {{n}} {{args}}

# Add `--merge` to merge it. A failing test that fails on the PR's merge base too is reported, not red; a test binary over 10 minutes is killed.
# Every step, tests and rt-check too (what `just pr-verify` used to run): before a release
pr-verify-full n *args:
    python3 -I scripts/pr-verify.py --full {{n}} {{args}}

# The gate can be red for what main already has; this is red only for what you bring. Another branch to compare with: `just layout-new origin/x`
# The layout problems this branch adds since it left main, by file and function
layout-new ref="origin/main":
    python3 -I scripts/layout-gate.py --since {{ref}}

# After fixing layout problems: lower layout-baseline.txt (it refuses to record a worse one)
layout-baseline:
    python3 -I scripts/layout-gate.py --record

# `--record` lowers the budget after removing some; `--record --allow-worse` raises it (say why in the pull request).
# Cargo.lock's outside packages against lockfile-budget.txt: red when there are more, or more in several versions
lockfile-budget *args:
    python3 -I scripts/lockfile-budget.py {{args}}

# Add a crate: `just new contract tempo-map project/tempo`, `just new impl transport-engine project/transport`
new kind name feature="":
    cargo xtask new {{kind}} {{name}} {{feature}}

# How many crates recompile when each crate is edited, widest first
rebuilds:
    cargo xtask layout --rebuilds

# The helpers the engine runs beside itself: `clap-scan`, the plug-in scan's
# (a scan without it fails). Built where cargo puts the engine and the app.
helpers:
    cargo build -p clap-host --bin clap-scan
    cargo build -p sandboxed-plugin

# Run the engine. It exports to otel.fasttrackstudio.app when FTS_OTLP_INGEST_KEY is set (it is baked in at build time),
# or to the collector OTEL_EXPORTER_OTLP_ENDPOINT names (e.g. http://localhost:4318); neither: nothing.
# OTEL_SDK_DISABLED=true or FTS_TELEMETRY=off stops it (docs/telemetry.md)
engine: helpers
    cargo run --bin engine

# Null every reference session against the old engine's render, and print the table (needs the renders: thebattleship)
reference:
    cargo test --workspace --test reference -- --ignored --nocapture

# The owner's two setlists' charts through the MIDI and back, engraved, with their lyrics; prints the table and checks
# features/music/CHARTS.md (needs the setlists on this machine). `UPDATE_CHARTS=1 just charts` rewrites the table.
charts:
    cargo test -p chart-apply --lib tests::charts:: -- --ignored --nocapture

# Write old-session's fixtures again with old Studio's own writers, from `old`, a checkout of old Studio at
# 6985ad98f (only read: the writer builds in its own folder). Remove the fixture folders first; it won't overwrite.
old-session-fixtures old out="features/project/import/old-session/fixtures":
    #!/usr/bin/env bash
    set -euo pipefail
    writer=features/project/import/old-session/fixtures/writer
    case "$(git -C '{{old}}' rev-parse HEAD)" in 6985ad98f*) ;; *) echo "{{old}} isn't old Studio at 6985ad98f" >&2; exit 1 ;; esac
    sed 's#@OLD_STUDIO@#{{old}}#g' "$writer/Cargo.toml.in" > "$writer/Cargo.toml"
    cp '{{old}}/Cargo.lock' "$writer/Cargo.lock"
    cargo run --manifest-path "$writer/Cargo.toml" -- '{{out}}'

# Rust edits reach the running window in a second or two (docs/dev/hot-patch.md); extra args go to dx.
# kache is off for this build only (dx's hot-patch link fails with it; every other build keeps it).
# `DX=<path>` picks the dx: the workspace's dioxus rev (`dx --version`: 0.8.0-alpha.3 (430cfb5)).
# An app's window under `dx serve`, hot-patched: `just serve session|signal|ignition|keyflow|studio`
serve app *args="":
    #!/usr/bin/env bash
    set -euo pipefail
    case "{{app}}" in
      # Blitz windows: dx's `desktop` would build them as webview apps (on
      # Linux the webview crates then fail for want of dbus-1).
      session) package=session-app bin=session renderer="--renderer native" ;;
      signal) package=signal-app bin=signal renderer="--renderer native" ;;
      # dx's dev server on :8083, beside Signal's :8081 and Ignition's :8082.
      keyflow) package=keyflow-app bin=keyflow renderer="--renderer native --port 8083" ;;
      ignition) package=ignition bin=ignition ;;
      studio) package=studio bin=studio ;;
      *) echo "just serve session|signal|ignition|keyflow|studio" >&2; exit 2 ;;
    esac
    export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
    # The libraries the window loads at run time (Linux: Wayland, X11, Vulkan;
    # devenv.nix), as every other window recipe gives them: dx's app inherits it.
    export LD_LIBRARY_PATH="${STUDIO_WINDOW_LIBRARY_PATH:-}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
    cd "apps/{{app}}"
    RUSTC_WRAPPER="" exec "${DX:-dx}" serve --platform desktop -p "$package" --bin "$bin" ${renderer:-} --hot-patch true {{args}}

# The app on a session folder (made if it isn't there) or a .rpp, in a window.
# `--people 2` opens a second person's window. Built first, then run with the
# libraries the window loads (devenv.nix), so cargo never sees them
studio path="" *args="": helpers
    cargo build -p studio
    LD_LIBRARY_PATH="${STUDIO_WINDOW_LIBRARY_PATH:-}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
    VK_ADD_DRIVER_FILES="$(ls "${STUDIO_VK_ICD_DIR:-/nonexistent}"/*.json 2>/dev/null | paste -sd:)" \
    target/debug/studio {{path}} {{args}}

# The iPhone app on this desktop (docs/one-app.md): Studio with the `phone`
# feature, at the phone's size, its library in <data>/studio-ios, with the
# window's libraries (devenv.nix). `--realtime`, `--setlist <name>`, `--tab <tab>`,
# `--song <n>`. Its own target folder, so `just studio` stays the desktop's.
studio-phone *args="":
    cargo build -p studio --features phone --target-dir target/phone
    LD_LIBRARY_PATH="${STUDIO_WINDOW_LIBRARY_PATH:-}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
    VK_ADD_DRIVER_FILES="$(ls "${STUDIO_VK_ICD_DIR:-/nonexistent}"/*.json 2>/dev/null | paste -sd:)" \
    target/phone/debug/studio {{args}}

# The owner's Merry and Bright setlist made Studio's own (read only from his vault; written to `to`):
# every song's .rpp a session, its media played where it is, the library's songs and the setlist.
# `just setlist-import --charts` also lays each song's .kf (and .lrc) into its session.
setlist-import *args="":
    cargo build --profile release-fast -p studio
    OTEL_SDK_DISABLED=true RUST_LOG=error target/release-fast/studio import-setlist \
        "${MERRY_AND_BRIGHT:-/run/media/Development/setlists/merry-and-bright/vault/Setlists/Merry & Bright - CBU Christmas 2026.md}" \
        "${SETLIST_DATA:-/run/media/Development/studio-data/merry-and-bright}" --id merry-and-bright {{args}}

# Step 3: the same, each song's .kf (and .lrc) laid into its session, its bar 1 on the session's SONGSTART;
# the report (how each chart's sections line up with the session's regions) in <data>/import-report.txt
setlist-charts:
    just setlist-import --charts | tee "${SETLIST_DATA:-/run/media/Development/studio-data/merry-and-bright}/import-report.txt"

# Each region of the owner's .rpp, heard where the imported session plays it: the audio at each region's start
# cross-correlated with his recording (0 ms: in sync), and where the session's region of that name is.
# `just setlist-sync-check "Silent Night"` (add `--playing` to seek while playing, `--rate 44100` for another rate).
# Checks a copy: the data folder may be open in a Studio.
setlist-sync-check song *args="":
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build -q --profile release-fast -p studio
    data="${SETLIST_DATA:-/run/media/Development/studio-data/merry-and-bright}"
    vault="${MERRY_AND_BRIGHT_SONGS:-/run/media/Development/setlists/merry-and-bright/vault/Libraries/Christmas}"
    copy="$(mktemp -d)"; mkdir -p "$copy/{{song}}"; cp "$data/Songs/{{song}}/{{song}}.session" "$copy/{{song}}/"
    OTEL_SDK_DISABLED=true RUST_LOG=error target/release-fast/studio sync-check "$vault/{{song}}/{{song}}.RPP" "$copy/{{song}}" {{args}}
    rm -rf "$copy"

# JT's Senior Recital made Studio's own (read only from his recital folder; written to
# studio-data/recital): the show (one REAPER project) a session, each song a part of it; Out of the
# Black a session of its own from its light show (show-import: its lighting tracks and scenes, the
# venue's patch) with its recording. `just setlist recital --dmx-to 127.0.0.1` then plays it, lit.
recital-import *args="":
    cargo build --profile release-fast -p studio
    OTEL_SDK_DISABLED=true RUST_LOG=error target/release-fast/studio import-setlist \
        "${RECITAL:-/run/media/Development/fts-dev/recital}/vault/Setlists/JT's Senior Recital.md" \
        "${SETLIST_DATA:-/run/media/Development/studio-data/recital}" --id recital \
        --show "${RECITAL:-/run/media/Development/fts-dev/recital}/show-v2/Sr. Recital Showcase Project/Sr. Recital Showcase.RPP" \
        --lighting features/lighting/shared/lighting-data/data --venue room138-cbu --lighting-set jt-recital --charts {{args}} \
        | tee "${SETLIST_DATA:-/run/media/Development/studio-data/recital}/import-report.txt"

# The USB DMX adapter, first plug-in (#1157): lists the serial ports with their USB ids, uses the one that
# reports FTDI's 0403:6001 (DMX_USB=<path | serial:N> when there are several), sends `levels` (`1=255,2=128`;
# every other channel 0) for `seconds`, and reports frames written and dropped, the frame period, the break,
# reconnections (unplug it and plug it in while it runs). `just dmx-usb`, `just dmx-usb 3600 1=255`.
dmx-usb seconds="10" levels="":
    DMX_USB_SECONDS={{seconds}} DMX_USB_LEVELS="{{levels}}" cargo test -q -p dmx-artnet --lib -- --ignored --nocapture --exact tests::device::a_real_converter

# The serial ports with their USB ids, the DMX adapter marked; opens nothing.
dmx-usb-ports:
    cargo test -q -p dmx-artnet --lib -- --ignored --nocapture --exact tests::device::serial_ports

# Studio on an imported setlist, its first song loaded, every song a switch away: `just setlist`
# (Merry and Bright), `just setlist recital --dmx-to 127.0.0.1` (a viewer), `just setlist recital --dmx-usb
# /dev/ttyUSB0` (a USB DMX converter; `serial:<number>` finds it by serial number). Its songs and setlists are
# studio-data/<id> (SETLIST_DATA names another); more `--setlist <id>` from there open more.
setlist id="merry-and-bright" *args="": helpers
    cargo build --profile release-fast -p studio
    STUDIO_SONGS="${SETLIST_DATA:-/run/media/Development/studio-data/{{id}}}/Songs" \
    STUDIO_SETLISTS="${SETLIST_DATA:-/run/media/Development/studio-data/{{id}}}/Setlists" \
    LD_LIBRARY_PATH="${STUDIO_WINDOW_LIBRARY_PATH:-}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
    VK_ADD_DRIVER_FILES="$(ls "${STUDIO_VK_ICD_DIR:-/nonexistent}"/*.json 2>/dev/null | paste -sd:)" \
    target/release-fast/studio --setlist {{id}} {{args}}

# A rehearsal of following without Ableton (#1158): what Live would send (MIDI clock, pointer and the song
# notes; `--mtc` timecode) generated from the recital's follow table, played out of a virtual MIDI port
# "Studio rehearsal". It prints the `studio do` line that points the following Studio at it.
# `just rehearse-follow --from 18` (an entry), `--from-beat 4086 --until-beat 4106`, `--mtc`.
rehearse-follow *args="":
    cargo build -q --profile release-fast -p studio
    OTEL_SDK_DISABLED=true RUST_LOG=error target/release-fast/studio rehearse \
        "${SETLIST_DATA:-/run/media/Development/studio-data/recital}/Setlists/recital.arrangement.json" {{args}}

# The stage desk: old Studio's Stage, Studio on a setlist in three windows of the one engine (apps/studio/src/stage.rs):
# "Studio — <set>" (the progress bar, the arrangement and the mixer) in the middle, "Chart — <set>" (the chart over
# the lyrics) on the left, "Lighting — <set>" (Ignition; a studio project's: the mixer) on the right. On KDE Studio
# puts each full-screen on its monitor itself, by a KWin script it loads and unloads. `just stage-desk recital`
stage-desk id="merry-and-bright" *args="":
    just setlist {{id}} --stage-desk {{args}}

# The same, optimised (release-fast: what `just golden-bench` measures): what to
# judge speed on. `just studio-fast <folder>`
studio-fast path="" *args="": helpers
    cargo build --profile release-fast -p studio
    LD_LIBRARY_PATH="${STUDIO_WINDOW_LIBRARY_PATH:-}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
    VK_ADD_DRIVER_FILES="$(ls "${STUDIO_VK_ICD_DIR:-/nonexistent}"/*.json 2>/dev/null | paste -sd:)" \
    target/release-fast/studio {{path}} {{args}}

# Every phone page shot headless by Studio itself (apps/studio/gallery/phone.txt; `--windowed` to check against a real
# window, `--only <word>`, `--help`), with the window's libraries so the 3D stage draws.
phone-gallery *args="":
    cargo build --profile release-fast -p studio -p visualizer-3d
    LD_LIBRARY_PATH="${STUDIO_WINDOW_LIBRARY_PATH:-}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
    VK_ADD_DRIVER_FILES="$(ls "${STUDIO_VK_ICD_DIR:-/nonexistent}"/*.json 2>/dev/null | paste -sd:)" \
    target/release-fast/studio gallery {{args}}

# Session's desktop pages (apps/studio/gallery/session.txt: the ruler open, the title bar's menus, the status panels,
# Settings, playing) shot headless by Session itself at 1440x900, 2 pixels a point, on a copy of the demo song, into
# target/gallery/session/ (`--out <folder>`, `--only <word>`, `--windowed` to check against a real window).
gallery-desktop *args="":
    cargo build --profile release-fast -p session-app
    "${CARGO_TARGET_DIR:-target}"/release-fast/session gallery apps/studio/gallery/session.txt --desktop --open apps/studio/gallery/DemoSong {{args}}

# The golden bench's script on your screen: the golden session (a fresh copy in
# target/golden-open/unbreakable) in a real window, playing, its view moved one
# step a presented frame (scroll, zoom, rows zoom, deep zoom, fast pans back and
# forth); each phase's fps on your display at the end, in the terminal and in
# target/golden-open/unbreakable/bench-report.txt. The window stays open.
studio-bench: helpers
    cargo build --profile release-fast -p studio
    rm -rf target/golden-open/unbreakable && mkdir -p target/golden-open/unbreakable
    cp features/ui/bench/golden-session/fixture/unbreakable.session target/golden-open/unbreakable/
    cp -r features/ui/bench/golden-session/fixture/Peaks target/golden-open/unbreakable/
    STUDIO_BENCH=1 OTEL_SDK_DISABLED=true \
    LD_LIBRARY_PATH="${STUDIO_WINDOW_LIBRARY_PATH:-}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
    VK_ADD_DRIVER_FILES="$(ls "${STUDIO_VK_ICD_DIR:-/nonexistent}"/*.json 2>/dev/null | paste -sd:)" \
    target/release-fast/studio target/golden-open/unbreakable

# The orchestra session (the Ode to Joy excerpt alone on the 17 orchestra
# tracks, features/ui/bench/golden-session/orchestra) in a real window, from a
# fresh copy in target/golden-open/orchestra: what the score style is judged on.
studio-orchestra *args="": helpers
    cargo build --profile release-fast -p studio
    rm -rf target/golden-open/orchestra && mkdir -p target/golden-open/orchestra
    cp features/ui/bench/golden-session/orchestra/orchestra.session target/golden-open/orchestra/
    OTEL_SDK_DISABLED=true \
    LD_LIBRARY_PATH="${STUDIO_WINDOW_LIBRARY_PATH:-}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
    VK_ADD_DRIVER_FILES="$(ls "${STUDIO_VK_ICD_DIR:-/nonexistent}"/*.json 2>/dev/null | paste -sd:)" \
    target/release-fast/studio target/golden-open/orchestra --screenset Score {{args}}

# The golden bench headless under samply (no frame pointers needed): the
# profile (open it with `samply load target/profiles/golden-bench.json.gz`,
# the Firefox Profiler's flame graph and call tree), its main thread as
# text, and an SVG flame graph (target/profiles/golden-bench.svg).
profile *args="--screensets Session --rounds 1":
    cargo build --profile release-fast -p studio --features showcase --bin golden-bench
    mkdir -p target/profiles
    OTEL_SDK_DISABLED=true RUST_LOG=warn \
    LD_LIBRARY_PATH="${STUDIO_WINDOW_LIBRARY_PATH:-}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
    VK_ADD_DRIVER_FILES="$(ls "${STUDIO_VK_ICD_DIR:-/nonexistent}"/*.json 2>/dev/null | paste -sd:)" \
    nix shell nixpkgs#samply -c samply record --save-only --unstable-presymbolicate --rate 2000 \
        -o target/profiles/golden-bench.json.gz target/release-fast/golden-bench {{args}} > target/profiles/golden-bench.log
    python3 -I scripts/profile-summary.py target/profiles/golden-bench.json.gz golden-bench 60 --collapsed target/profiles/golden-bench.folded
    nix shell nixpkgs#inferno -c inferno-flamegraph --title "golden-bench: main thread" --width 2400 < target/profiles/golden-bench.folded > target/profiles/golden-bench.svg
    @echo "flame graph: target/profiles/golden-bench.svg; interactive: samply load target/profiles/golden-bench.json.gz"

# A script run against a real session, headless (`studio::harness`): the
# golden session fresh from the fixture, opened by an offline engine on a
# relay on 127.0.0.1, everyone the script names joining with a copy and a
# window of their own. Exact by default (the same state and pictures every
# run); `--live` runs as the desktop window does, `--gpu` renders each frame
# on the GPU, `--trace x.json` writes every span for Perfetto. What it
# writes goes in target/harness. `just harness apps/studio/harness/together.harness --live --gpu`
harness script *args="":
    cargo build --profile release-fast -p studio --features showcase --bin studio-harness
    mkdir -p target/harness
    OTEL_SDK_DISABLED=true RUST_LOG="${RUST_LOG:-error}" \
    LD_LIBRARY_PATH="${STUDIO_WINDOW_LIBRARY_PATH:-}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
    VK_ADD_DRIVER_FILES="$(ls "${STUDIO_VK_ICD_DIR:-/nonexistent}"/*.json 2>/dev/null | paste -sd:)" \
    target/release-fast/studio-harness {{script}} --out target/harness {{args}}

# The same run under samply: the main thread's flame graph
# (target/profiles/harness.svg) and its summary, every thread in the
# profile (`samply load target/profiles/harness.json.gz`).
harness-profile script *args="":
    cargo build --profile release-fast -p studio --features showcase --bin studio-harness
    mkdir -p target/harness target/profiles
    OTEL_SDK_DISABLED=true RUST_LOG="${RUST_LOG:-error}" \
    LD_LIBRARY_PATH="${STUDIO_WINDOW_LIBRARY_PATH:-}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
    VK_ADD_DRIVER_FILES="$(ls "${STUDIO_VK_ICD_DIR:-/nonexistent}"/*.json 2>/dev/null | paste -sd:)" \
    nix shell nixpkgs#samply -c samply record --save-only --unstable-presymbolicate --rate 2000 \
        -o target/profiles/harness.json.gz target/release-fast/studio-harness {{script}} --out target/harness {{args}} > target/profiles/harness.log
    python3 -I scripts/profile-summary.py target/profiles/harness.json.gz studio-harness 60 --collapsed target/profiles/harness.folded
    nix shell nixpkgs#inferno -c inferno-flamegraph --title "studio-harness: main thread" --width 2400 < target/profiles/harness.folded > target/profiles/harness.svg
    @echo "flame graph: target/profiles/harness.svg; interactive: samply load target/profiles/harness.json.gz"

# The golden session with a crowd of made-up collaborators (each a real
# copy of the session, joined as another machine joins), moving items and
# groups of them, writing MIDI notes, turning volumes, renaming, recolouring
# and reordering tracks, pressing mutes, selecting and playing, in places of
# their own in the song. Every run starts from a fresh copy of the fixture
# (target/golden-open/crowd/unbreakable, made again each time; the fixture is never
# written), so it runs the same over and over. A frame the window was busy
# for is told on the terminal with what ran longest.
studio-crowd people="3": helpers
    cargo build --profile release-fast -p studio
    rm -rf target/golden-open/crowd && mkdir -p target/golden-open/crowd/unbreakable
    cp features/ui/bench/golden-session/fixture/unbreakable.session target/golden-open/crowd/unbreakable/
    cp -r features/ui/bench/golden-session/fixture/Peaks target/golden-open/crowd/unbreakable/
    STUDIO_CROWD={{people}} OTEL_SDK_DISABLED=true RUST_LOG="${RUST_LOG:-warn}" \
    LD_LIBRARY_PATH="${STUDIO_WINDOW_LIBRARY_PATH:-}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
    VK_ADD_DRIVER_FILES="$(ls "${STUDIO_VK_ICD_DIR:-/nonexistent}"/*.json 2>/dev/null | paste -sd:)" \
    target/release-fast/studio target/golden-open/crowd/unbreakable

# The arrangement alone in a window (winit and vello, no Dioxus): the golden
# session through the bench's script, each phase's fps on your display at the
# end. `just arrangement-raw --once` closes it then.
arrangement-raw *args="":
    cargo build --profile release-fast -p arrangement-raw
    LD_LIBRARY_PATH="${STUDIO_WINDOW_LIBRARY_PATH:-}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
    VK_ADD_DRIVER_FILES="$(ls "${STUDIO_VK_ICD_DIR:-/nonexistent}"/*.json 2>/dev/null | paste -sd:)" \
    OTEL_SDK_DISABLED=true target/release-fast/arrangement-raw {{args}}

# One view in a window, fast to rebuild: `just bench arrangement --fixture stress`,
# `just bench mixer --session Song`. The crates around the view build at
# opt-level 0 (their own keys; nothing else's change): a one-line edit in
# timeline-view is back on screen in about 3 s instead of 5 (features/ui/README.md).
bench_fast := "--config profile.dev.package.timeline-view.opt-level=0 --config profile.dev.package.timeline-view-model.opt-level=0 --config profile.dev.package.view-shell.opt-level=0 --config profile.dev.package.view-bench.opt-level=0"

# The chart view alone builds in its own small app (`chart-bench`, no other view in it): `just bench chart`,
# the engraved page and its input modes, on a made-up chart (`--fixture <name>` of
# keyflow-lang/fixtures/charts) or `--file song.kf`. It is the performer's Music Stand too (the engraved chart,
# reflowing on a narrow window): there is no other chart view.
chart_fast := "--config profile.dev.package.notation-view.opt-level=0 --config profile.dev.package.chart-bench.opt-level=0"

bench view *args="":
    #!/usr/bin/env bash
    set -euo pipefail
    export LD_LIBRARY_PATH="${STUDIO_WINDOW_LIBRARY_PATH:-}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
    export VK_ADD_DRIVER_FILES="$(ls "${STUDIO_VK_ICD_DIR:-/nonexistent}"/*.json 2>/dev/null | paste -sd:)"
    case "{{view}}" in
      chart)
        cargo build -p chart-bench {{chart_fast}}
        exec target/debug/chart-bench {{args}} ;;
      *)
        cargo build -p view-bench {{bench_fast}}
        exec target/debug/view-bench {{view}} {{args}} ;;
    esac

# The same view joined to a running studio's session: `just bench-join arrangement 127.0.0.1:<port>`
bench-join view at *args="":
    cargo build -p view-bench-join
    LD_LIBRARY_PATH="${STUDIO_WINDOW_LIBRARY_PATH:-}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
    VK_ADD_DRIVER_FILES="$(ls "${STUDIO_VK_ICD_DIR:-/nonexistent}"/*.json 2>/dev/null | paste -sd:)" \
    target/debug/view-bench-join {{view}} --join {{at}} {{args}}

# The golden session (features/ui/bench/golden-session) at the owner's display,
# 5120x1440, opened as the app opens it and driven headless through a fixed script
# (scroll, zoom, the rows' zoom, a mixer scroll) while it plays; one table of frame
# times and the screen report's keys, each frame drawn on this machine's GPU
# (offscreen, as the window draws it). Release-fast: what is measured is what runs.
# `just golden-bench --screensets Session,Mix --hz 120 --rounds 1`
golden-bench *args="":
    cargo build --profile release-fast -p studio --features showcase --bin golden-bench
    LD_LIBRARY_PATH="${STUDIO_WINDOW_LIBRARY_PATH:-}${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
    VK_ADD_DRIVER_FILES="$(ls "${STUDIO_VK_ICD_DIR:-/nonexistent}"/*.json 2>/dev/null | paste -sd:)" \
    OTEL_SDK_DISABLED=true target/release-fast/golden-bench {{args}} 2> target/golden-bench.log

# The same, drawn off screen for two seconds, printing what it showed: no display, no window build
studio-headless path="" *args="": helpers
    cargo run -p studio --no-default-features -- {{path}} --headless {{args}}

# Every package's tests, run on its own, written to TESTS.md (`-- --only a,b` reruns a few)
tests-md *args:
    python3 scripts/tests-md.py {{args}}

# The test targets behind `required-features` (the effects' parameter round trips, which need the plug-in shell), each package with its own features; TESTS.md includes them
test-gated:
    python3 scripts/tests-md.py --gated

# The crates of 300 lines or more with no test that runs, the largest first; compiles nothing (`--lines 1000`, `--json`)
test-gaps *args:
    python3 -I scripts/test-gaps.py {{args}}

# Check every package on its own (a feature another package switches on doesn't count)
each-alone *args:
    python3 scripts/tests-md.py --each-alone {{args}}

# ── the showcase: scripted people in Studio's windows, filmed (apps/showcase/README.md) ──

# A script on real windows in one session (the release-fast build: a 15 s three-window clip in about 7 s), filmed into target/showcase/ (`just showcase everything --steps --png-at 3.5`)
showcase script="three-clients" *args="":
    OTEL_SDK_DISABLED=true RUST_LOG=error cargo run -q --profile release-fast -p studio --features showcase --bin studio-showcase -- run {{script}} {{args}}

# Ignition's main pages (apps/ignition/gallery/pages.txt) at desktop, iPad and iPhone sizes, 2 pixels a point, on the
# made-up library in a home of its own, into docs/ignition/pages/ (README.md the index): `just ignition-pages-gallery`
ignition-pages-gallery:
    cargo build --profile release-fast -p ignition -p visualizer-3d --bin ignition --bin visualizer-3d --example made_up_library
    rm -rf target/ignition-gallery && mkdir -p target/ignition-gallery/home
    target/release-fast/examples/made_up_library target/ignition-gallery/library
    rm -rf docs/ignition/pages
    HOME="$PWD/target/ignition-gallery/home" STUDIO_SONGS="$PWD/target/ignition-gallery/library/Songs" \
    STUDIO_SETLISTS="$PWD/target/ignition-gallery/library/Setlists" STUDIO_LIGHTS_LINK=0 OTEL_SDK_DISABLED=true RUST_LOG=error \
    target/release-fast/ignition gallery apps/ignition/gallery/pages.txt --density 2 --readme "Ignition's pages" \
        --sizes "Desktop:1440x900,Desktop:1920x1080,iPad:1194x834,iPad:1366x1024,iPhone:844x390,iPhone:390x844" \
        --out docs/ignition/pages
    mv docs/ignition/pages/studio.log target/ignition-gallery/
    rm -f docs/ignition/pages/last-setlist.json
    du -sh docs/ignition/pages

# One gallery shot taken from a script's moment (the whole app): `just showcase-shot "Three people on one project" --theme ableton`
showcase-shot name *args="":
    OTEL_SDK_DISABLED=true RUST_LOG=error cargo run -q --profile release-fast -p studio --features showcase --bin studio-showcase -- shot "{{name}}" {{args}}

# One gallery shot of one view on a fixture, fast (no engine): `just shot Arrangement --theme studio`
shot name *args="":
    OTEL_SDK_DISABLED=true RUST_LOG=error cargo run -q -p showcase -- shot "{{name}}" {{args}}

# Every fast gallery shot in every theme and the gallery page (docs/showcase/gallery); `--check` says which look changed
gallery *args="":
    OTEL_SDK_DISABLED=true RUST_LOG=error cargo run -q -p showcase -- gallery {{args}}

# One clip per arrangement gesture in every theme, and the page (docs/showcase/interactions)
interactions *args="":
    OTEL_SDK_DISABLED=true RUST_LOG=error cargo run -q -p showcase -- interactions {{args}}

# Rebuild the golden session (Unbreakable) from its source, on a machine that has it: GOLDEN_SOURCE=<.session> to name another
golden:
    cargo run -q -p golden-session --example build

# The showcase's tests: the kit, the gallery and the interactions, and three real windows in a session
showcase-test:
    OTEL_SDK_DISABLED=true cargo test -q -p showcase-kit -p showcase
    OTEL_SDK_DISABLED=true cargo test -q -p studio --features showcase --lib -- tests::showcase::

# Make what the README shows into docs/showcase/: the clips, the step clips, the gallery, the interactions
showcase-publish:
    just showcase three-clients --out target/showcase/publish
    just showcase everything --steps --out target/showcase/publish
    just showcase chart --steps --out target/showcase/publish
    just showcase ignition --steps --out target/showcase/publish
    just showcase signal --out target/showcase/publish
    mkdir -p docs/showcase/steps
    cp target/showcase/publish/three-clients.gif target/showcase/publish/everything.gif target/showcase/publish/chart.gif target/showcase/publish/ignition.gif target/showcase/publish/signal.gif docs/showcase/
    cp target/showcase/publish/everything-*.gif target/showcase/publish/chart-*.gif target/showcase/publish/ignition-*.gif docs/showcase/steps/
    rm -f docs/showcase/steps/everything-start.gif docs/showcase/steps/chart-start.gif docs/showcase/steps/ignition-start.gif
    just gallery --out docs/showcase/gallery
    OTEL_SDK_DISABLED=true RUST_LOG=error cargo run -q --profile release-fast -p studio --features showcase --bin studio-showcase -- shot "Three people on one project" --out docs/showcase/gallery/studio/three-people-on-one-project.png
    OTEL_SDK_DISABLED=true RUST_LOG=error cargo run -q --profile release-fast -p studio --features showcase --bin studio-showcase -- shot "Chart following playback" --out docs/showcase/gallery/studio/chart-following-playback.png
    OTEL_SDK_DISABLED=true RUST_LOG=error cargo run -q --profile release-fast -p studio --features showcase --bin studio-showcase -- shot "Chart on a phone following playback" --out docs/showcase/gallery/studio/chart-on-a-phone-following-playback.png
    OTEL_SDK_DISABLED=true RUST_LOG=error cargo run -q --profile release-fast -p studio --features showcase --bin studio-showcase -- shot "Ignition" --out docs/showcase/gallery/studio/ignition.png
    OTEL_SDK_DISABLED=true RUST_LOG=error cargo run -q --profile release-fast -p studio --features showcase --bin studio-showcase -- shot "Stage following playback" --out docs/showcase/gallery/studio/stage-following-playback.png
    OTEL_SDK_DISABLED=true RUST_LOG=error cargo run -q --profile release-fast -p studio --features showcase --bin studio-showcase -- shot "Cue editor" --out docs/showcase/gallery/studio/cue-editor.png
    OTEL_SDK_DISABLED=true RUST_LOG=error cargo run -q --profile release-fast -p studio --features showcase --bin studio-showcase -- shot "Signal, played live" --out docs/showcase/gallery/studio/signal-played-live.png
    OTEL_SDK_DISABLED=true RUST_LOG=error cargo run -q --profile release-fast -p studio --features showcase --bin studio-showcase -- shot "A chain played live" --out docs/showcase/gallery/studio/a-chain-played-live.png
    just interactions --theme studio --out docs/showcase/interactions
    du -sh docs/showcase

# The theme packs kept in their own repositories (ableton, protools), at their pinned commits, into the themes folder
themes into="":
    scripts/themes.sh "{{into}}"

# A theme pack's gallery, drawn by the showcase in each of its themes, and the README's gallery: `just theme-gallery fts`, or a folder with the outside packs' (`just themes`)
theme-gallery pack="fts":
    #!/usr/bin/env bash
    set -euo pipefail
    case "{{pack}}" in
      fts) folder=features/ui/themes/fts; looks="studio=Console" ;;
      *) folder="{{pack}}"; name=$(basename "$folder"); name=${name#studio-}; name=${name%-theme}
         case "$name" in
           ableton) looks="ableton=Dark ableton-light=Light" ;;
           protools) looks="pro-tools=Dark pro-tools-classic=Classic" ;;
           *) echo "no showcase themes for pack $name" >&2; exit 2 ;;
         esac
         export STUDIO_THEMES="${STUDIO_THEMES:-$(dirname "$folder")}" ;;
    esac
    for look in $looks; do
      theme=${look%%=*}
      OTEL_SDK_DISABLED=true RUST_LOG=error cargo run -q -p showcase -- stills --theme "$theme" --out "$folder/gallery"
      # The gesture clips join (`showcase interactions --theme "$theme" --out "$folder/gallery/clips"`) once they draw the window's body.
    done
    cargo run -q -p theme --bin daw-theme -- readme "$folder" $looks

# The two-process test (two real Studios on one folder, hosting and joining)
# run `runs` times in `copies` parallel loops, as a soak under load: stops
# at the first failure and keeps its whole output in target/soak/. The gate
# for its launcher race (two Studios started on one new folder at once both
# hosted it, 1 run in ~10 under load) is 200 passes in a row.
soak-two-processes runs="25" copies="8":
    #!/usr/bin/env bash
    set -uo pipefail
    bin=$(cargo test -p studio --test integration --no-run 2>&1 | grep -o 'target/debug/deps/integration-[0-9a-f]*' | tail -1)
    mkdir -p target/soak && rm -f target/soak/*
    loop() { for n in $(seq 1 {{runs}}); do "$bin" --ignored two_processes:: --test-threads=3 > "target/soak/$1-$n.log" 2>&1 || { echo "FAIL: copy $1, run $n (target/soak/$1-$n.log)"; touch target/soak/failed; return 1; }; rm "target/soak/$1-$n.log"; [ -e target/soak/failed ] && return 1; done; }
    for c in $(seq 1 {{copies}}); do loop "$c" & done
    wait
    if [ -e target/soak/failed ]; then exit 1; fi
    echo "{{runs}} x {{copies}} = $(({{runs}} * {{copies}})) passes in a row"

# Sixteen copies of one song over a network that loses, repeats and delays, for an
# hour of the session's own clock (some 40 minutes here). A failure names its seed.
soak-sync:
    cargo test -p project-document --lib -- --ignored --nocapture an_hour_of_sixteen_copies

# studio-connect-ableton (the friend's one download: Studio Link into Live), for this computer.
# The two that ship: `just studio-connect-ableton-mac` on a Mac (universal), `just studio-connect-ableton-windows`
# on Windows; or CI's `studio-connect-ableton` workflow, which builds both (.github/workflows/studio-connect-ableton.yml)
studio-connect-ableton:
    cargo build --release -p studio-connect-ableton
    @echo "target/release/studio-connect-ableton"

# The app builds: `dx bundle` on every platform, configured in each app's
# Dioxus.toml (apps/studio: the desktop's and the phone's); scripts/bundle/ adds only what
# dx doesn't do. The Mac's: target/desktop/Studio-<v>-macos-arm64.{dmg,zip},
# signed, notarized and stapled (NOTARIZE=0 signs only). On airlock.
bundle-macos:
    bash scripts/bundle/macos.sh

# target/desktop/Studio-<v>-linux-<arch>.{AppImage,deb}
bundle-linux:
    bash scripts/bundle/linux.sh

# Signal on this Linux desktop: a release build with its frame faces and factory library in
# ~/.local/share/signal-linux/<rev>/, `~/.local/bin/signal`, and a launcher entry with its icon.
# It never stops a running Signal (scripts/bundle/install-signal-linux.sh). PROFILE=release-fast
install-signal:
    bash scripts/bundle/install-signal-linux.sh

# Session for this person. A Mac: the signed app (built here, or ZIP=<its
# zip>) swapped into /Applications/Session.app, the one before kept as
# "Session (previous <v>).app". Linux: the release build in
# ~/.local/share/session-linux/<rev>/ and in the launcher.
# Both: `session` on the PATH (~/.local/bin). No system config.
install-session:
    APP=session bash scripts/desktop/install-app.sh

# Keyflow installed for this person, as Session is (scripts/desktop/install-app.sh).
# On a Mac the signed Keyflow.app into /Applications/Keyflow.app, the one before
# kept beside it (ZIP=<Keyflow-…-macos-arm64.zip> installs a build made elsewhere);
# on Linux ~/.local/share/keyflow-linux/<rev>/ with a launcher entry. Both link
# ~/.local/bin/keyflow.
install-keyflow:
    APP=keyflow bash scripts/desktop/install-app.sh

# Ignition installed for this person, as Session is, with its 3D stage beside it.
# A running one is stopped on a Mac: never during a show.
install-ignition:
    APP=ignition bash scripts/desktop/install-app.sh

# The iPhone app: `sim` (debug, for the simulator) or `device` (release,
# signed by whoever installs it). Prints the .app's path. LIBRARY=<folder>
# bundles a show (its Songs/ and Setlists/), VENUE=<folder> the stage's venue.
bundle-ios mode="sim":
    bash scripts/bundle/ios.sh {{mode}}

# Whether every iPhone app compiles for iOS, with no bundle made: on a Mac
# with Xcode, before a release's tag (`APPS="session signal"` for some).
check-ios:
    bash scripts/bundle/ios.sh check

# On a Mac: Apple silicon and Intel in one file, target/studio-connect-ableton/studio-connect-ableton-macos.zip
studio-connect-ableton-mac:
    command -v rustup >/dev/null && rustup target add aarch64-apple-darwin x86_64-apple-darwin || true
    cargo build --release -p studio-connect-ableton --target aarch64-apple-darwin
    cargo build --release -p studio-connect-ableton --target x86_64-apple-darwin --config 'target.x86_64-apple-darwin.rustflags=["-C", "target-cpu=x86-64"]'
    mkdir -p target/studio-connect-ableton
    lipo -create -output target/studio-connect-ableton/studio-connect-ableton target/aarch64-apple-darwin/release/studio-connect-ableton target/x86_64-apple-darwin/release/studio-connect-ableton
    # The dev shell's libiconv repointed at macOS's own, then signed ad hoc (a friend's Mac has no /nix/store).
    bash scripts/desktop/macos-libs.sh guard target/studio-connect-ableton/studio-connect-ableton
    codesign --force --sign - --identifier app.fasttrackstudio.studio-connect-ableton target/studio-connect-ableton/studio-connect-ableton
    cd target/studio-connect-ableton && rm -f studio-connect-ableton-macos.zip && ditto -c -k studio-connect-ableton studio-connect-ableton-macos.zip
    @echo "target/studio-connect-ableton/studio-connect-ableton-macos.zip"

# On a Mac with the Developer ID (airlock): target/studio-connect-ableton/Studio-Connect-Ableton.dmg, the
# universal installer as a double-clickable app, signed, notarized and stapled (NOTARIZE=0 signs only).
studio-connect-ableton-dmg: studio-connect-ableton-mac
    bash scripts/desktop/studio-connect-ableton-dmg.sh

# On Windows: target\x86_64-pc-windows-msvc\release\studio-connect-ableton.exe
studio-connect-ableton-windows:
    rustup target add x86_64-pc-windows-msvc
    cargo build --release -p studio-connect-ableton --target x86_64-pc-windows-msvc

# Studio on the web (docs/web.md): Signal's rig module beside the page,
# then `dx bundle`; served from target/dx/studio-web/release/web/public.
bundle-web: web-signal web-engine web-stage web-faces
    cd apps/studio-web && dx bundle --platform web -p studio-web --release --features split --wasm-split

# Signal's browser rig (apps/signal/web-assembly) copied to the page's public/signal/.
web-signal: (signal-into "apps/studio-web/public/signal")

# Signal's browser rig (apps/signal/web-assembly): its module and scripts, into `out`,
# with the factory's Worship rig (factory/), without the captures it names.
signal-into out:
    cargo build -q -p signal-web --target wasm32-unknown-unknown --release
    mkdir -p {{out}}
    cp target/wasm32-unknown-unknown/release/signal_web.wasm apps/signal/web-assembly/js/signal_rig.js apps/signal/web-assembly/js/signal_processor.js apps/signal/web-assembly/js/signal_module.js {{out}}/
    bash apps/signal/web-assembly/scripts/factory-into.sh {{out}}
    # The faces the FX row draws in a browser (signal-live-view's `web_face`).
    cargo run -q --release -p plugin-faces -- target/tmp/signal-web-faces
    rm -rf {{out}}/rig-faces
    cp -R target/tmp/signal-web-faces/rig-faces {{out}}/rig-faces

# What a phone draws its effects with, copied to the page's public/faces/.
web-faces: (faces-into "apps/studio-web/public/faces")

# Each effect's face for a phone (features/ui/plugin-ui/README.md, "On a phone"), into `out`.
faces-into out:
    rm -rf {{out}}
    cd features/ui/plugin-ui/face-library/factory && for face in */pro/phone.frame; do \
        at="{{justfile_directory()}}/{{out}}/$(dirname "$face")"; \
        mkdir -p "$at" && cp -r "$(dirname "$face")/face.styx" "$face" "$face.assets" "$at/"; \
    done

# The web audio engine (apps/studio-web/engine-assembly) copied to the page's public/engine/,
# with the fixture's media (the made-up songs' tracks play it) in public/engine/media/.
web-engine: (engine-into "apps/studio-web/public/engine")

# The web audio engine and the fixture's media, into `out` (and `out`/media/).
engine-into out:
    bash web/engine/build.sh
    test -f web/engine/dist/fixture/drums.wav || cargo run -q -p studio-web-engine --example fixture -- web/engine/dist/fixture
    mkdir -p {{out}}/media
    cp web/engine/dist/*.wasm web/engine/dist/*.js {{out}}/
    cp web/engine/dist/fixture/*.wav {{out}}/media/

# Ignition's stage (apps/studio-web/stage-page, its own wasm, bundled by dx) beside the
# page's (stage/), with the stage's own meshes (stage/meshes/) and, for the
# made-up library, Room 138, its profiles and its recording laid out
# as lighting-data's data/ (what Drive's Studio/Lighting/ holds), with
# gdtf/index.json naming the profiles (a folder can't be listed over HTTP).
web-stage: (stage-into "apps/studio-web/public/stage" "studio/stage")

# The stage's page for an app served where `base` says (`studio/stage`:
# Studio's /studio/stage/), with its meshes and data, into `out`.
stage-into out base:
    rm -rf target/dx/stage-page/release/web/public
    cd apps/studio-web/stage-page && dx bundle --platform web -p stage-page --release --base-path {{base}}
    rm -rf {{out}} && mkdir -p {{out}}/data/venues {{out}}/data/profiles {{out}}/data/goldens
    cp -r target/dx/stage-page/release/web/public/. {{out}}/
    cp -r features/lighting/stage/stage-3d/assets {{out}}/meshes
    cp -r features/lighting/shared/lighting-data/data/venues/room138-cbu {{out}}/data/venues/
    cp -r features/lighting/shared/lighting-data/data/gdtf {{out}}/data/gdtf
    cp features/lighting/shared/lighting-data/data/profiles/ignition.ig-profile {{out}}/data/profiles/
    cp features/lighting/shared/lighting-data/data/goldens/out-of-the-black.frames.zz {{out}}/data/goldens/
    cd {{out}}/data/gdtf && find . -name '*.gdtf' | sed 's|^\./||' | sort | jq -R . | jq -s . > index.json

# Each app of the family on the web (docs/apps.md, "Web"): studio-web's
# shell launched as that app with only its pages, served from
# target/dx/<package>/release/web/public. Session: the web audio engine
# beside it (engine/), for Synced · Follow · Full.
web-app-session:
    rm -rf target/dx/session/release/web/public
    cd apps/session && dx bundle --platform web -p session-app --bin session --release
    just engine-into target/dx/session/release/web/public/engine
    just faces-into target/dx/session/release/web/public/faces
    just landing-into session target/dx/session/release/web/public
    cp apps/studio-web/web/* apps/session/web/* target/dx/session/release/web/public/

# Ignition: the stage's page beside it (stage/, at /stage/ of its subdomain), and the
# engine, for the song's reference.
web-app-ignition:
    rm -rf target/dx/ignition/release/web/public
    cd apps/ignition && dx bundle --platform web -p ignition --release
    just stage-into target/dx/ignition/release/web/public/stage stage
    just engine-into target/dx/ignition/release/web/public/engine
    just landing-into ignition target/dx/ignition/release/web/public
    cp apps/studio-web/web/* target/dx/ignition/release/web/public/

# Ignition's web page while working on it, hot-reloaded, on every interface
# (port 8082): the stage's page beside it in apps/ignition/public/stage.
web-serve-ignition port="8082":
    test -d apps/ignition/public/stage || just stage-into apps/ignition/public/stage stage
    test -d apps/ignition/public/engine || just engine-into apps/ignition/public/engine
    # No Rust hot-patching (RSX and CSS still reload in place): its fat binary
    # links all of wasi-libc, which wants compiler-rt's soft-float builtins.
    cd apps/ignition && dx serve --platform web -p ignition --addr 0.0.0.0 --port {{port}} --hot-patch false

# Signal: apps/signal itself, built for the web, its browser rig beside it
# (signal/, at /signal/ of its subdomain). Live, with hot reload:
# `just signal-serve` (http://<host>:8081).
web-app-signal:
    rm -rf target/dx/signal/release/web/public
    cd apps/signal && dx bundle --platform web -p signal-app --bin signal --release
    just signal-into target/dx/signal/release/web/public/signal
    just engine-into target/dx/signal/release/web/public/engine
    just landing-into signal target/dx/signal/release/web/public
    cp apps/studio-web/web/* target/dx/signal/release/web/public/
    bash scripts/web-no-captures.sh target/dx/signal/release/web/public

# Signal's desktop window under dx serve, hot-patched (docs/dev/hot-patch.md,
# "Signal"): `just serve signal`. Its web build live: `just signal-serve`.
signal-dev *args="":
    just serve signal {{args}}

# Keyflow's window under `dx serve`, hot-patched, on a chart or a folder of
# charts: `just keyflow-dev features/music/keyflow/keyflow-lang/fixtures/charts`.
keyflow-dev *args="":
    #!/usr/bin/env bash
    set -euo pipefail
    # The charts as the app reads them under dx (KEYFLOW_CHARTS, ':' between).
    charts=""; for path in {{args}}; do charts="${charts:+$charts:}$(realpath "$path")"; done
    KEYFLOW_CHARTS="$charts" just serve keyflow

# Session's desktop window under `dx serve`, hot-patched (`just serve session`).
session-dev *args="":
    just serve session {{args}}

# The same on a fresh copy of the golden session (Unbreakable, its peaks; the
# audio where GOLDEN_MEDIA names it), in target/golden-open/session-dev: the
# session to test the UI on, the same every time.
session-dev-golden *args="":
    rm -rf target/golden-open/session-dev && mkdir -p target/golden-open/session-dev
    cp features/ui/bench/golden-session/fixture/unbreakable.session target/golden-open/session-dev/session-dev.session
    cp -r features/ui/bench/golden-session/fixture/Peaks target/golden-open/session-dev/
    just serve session --args "$PWD/target/golden-open/session-dev" {{args}}

# Signal's web build served live with hot reload, on every interface at
# :8081: its rig and faces into apps/signal/public/signal (dx serves the
# crate's public/), then `dx serve` from apps/signal.
signal-serve port="8081":
    [ -f apps/signal/public/signal/signal_web.wasm ] || just signal-into apps/signal/public/signal
    test -d apps/signal/public/engine || just engine-into apps/signal/public/engine
    cd apps/signal && dx serve --platform web -p signal-app --bin signal --addr 0.0.0.0 --port {{port}} --open false --hot-patch false

# FastTrackStudio, the hub (app.fasttrackstudio.app): its pages and Chart and
# Lyrics, the web audio engine beside it (engine/) for each song's reference.
web-app-fasttrackstudio:
    rm -rf target/dx/fasttrackstudio/release/web/public
    cd apps/fasttrackstudio && dx bundle --platform web -p fasttrackstudio --release
    just engine-into target/dx/fasttrackstudio/release/web/public/engine
    cp apps/studio-web/web/* target/dx/fasttrackstudio/release/web/public/

# Keyflow, the charts (keyflow.fasttrackstudio.app): the same crate as the desktop's,
# its sound beside it (engine/): the worklet, and the piano as a static file (below).
web-app-keyflow:
    rm -rf target/dx/keyflow/release/web/public
    cd apps/keyflow && dx bundle --platform web -p keyflow-app --bin keyflow --release
    just keyflow-engine-into target/dx/keyflow/release/web/public/engine ../assets
    cp apps/keyflow/web/* target/dx/keyflow/release/web/public/
    just landing-into keyflow target/dx/keyflow/release/web/public

# An app's landing page into its web bundle, as `landing/`: index.html and its files side
# by side. The server gives them as `/` and `/_site/`, never as /landing (docs/web/landing.md).
landing-into app public:
    cd web/site && bun src/build.ts
    rm -rf "{{public}}/landing" && mkdir "{{public}}/landing"
    cp web/site/dist/{{app}}/*.* web/site/dist/{{app}}/_site/* "{{public}}/landing/"

# The charts Keyflow's landing page types (web/site), engraved again by the app's
# engraver: after the charts in the example, or the engraving, changed.
keyflow-landing-frames:
    cargo run -p notation-view --example landing_frames -- target/landing-frames.json
    gzip -9 -n -c target/landing-frames.json > web/site/keyflow/frames.json.gz

# The landing pages in web/site/dist, a folder a domain.
landing:
    cd web/site && bun src/build.ts

# The pictures of Ignition and Signal on their landing pages, taken again of the apps as deployed.
landing-shots:
    node tests/web/landing-shots.mjs 'https://{app}.fasttrackstudio.app'

# The landing pages, and Keyflow's with its app on one origin, in headless Chrome (after `just web-app-keyflow`).
landing-check:
    node tests/web/landing-check.mjs target/dx/keyflow/release/web/public

# Keyflow's sound into `out`: the worklet's module and scripts (web/engine, built
# for wasm), and the piano, the Salamander Grand `.signalpack`, with its CC-BY
# credit (piano/). The module and the pack, 4 and 14 MB, are named by their hash
# in `hashed` (from `out`), and sound.json says their names: in the bundle that is
# /assets, which the server lets a browser keep for good; it keeps nothing of
# /engine, so there the piano would come over the network at every visit. The pack is
# 14 MB and never in git: it is `KEYFLOW_PIANO`, else the content folder's (where
# the desktop app looks too, THIRD_PARTY.md says how it's made). Fails when absent.
keyflow-engine-into out hashed="files":
    #!/usr/bin/env bash
    set -euo pipefail
    pack="${KEYFLOW_PIANO:-}"
    if [ -z "$pack" ]; then
        for dir in "${XDG_DATA_HOME:-$HOME/.local/share}" "$HOME/Library/Application Support"; do
            [ -f "$dir/FastTrackStudio/content/Salamander Grand.signalpack" ] && pack="$dir/FastTrackStudio/content/Salamander Grand.signalpack" && break
        done
    fi
    if [ -z "$pack" ] || [ ! -f "$pack" ]; then
        echo "keyflow-engine-into: no piano. Keyflow's browser build serves the Salamander Grand pack:" >&2
        echo "  set KEYFLOW_PIANO to the 'Salamander Grand.signalpack' file, or put it at" >&2
        echo "  <data dir>/FastTrackStudio/content/ (THIRD_PARTY.md says how it's made)." >&2
        exit 1
    fi
    bash web/engine/build.sh
    mkdir -p "{{out}}/piano" "{{out}}/{{hashed}}"
    (cd web/engine/dist && cp keyflow-engine.js studio-engine.js engine-processor.js decoder-worker.js media-decoder.wasm "{{absolute_path(out)}}/")
    module=web/engine/dist/studio-web-engine.wasm
    named() { echo "{{hashed}}/$1.$(sha256sum "$2" | cut -c1-16).$3"; }
    wasm="$(named studio-web-engine "$module" wasm)"
    piano="$(named salamander-grand "$pack" signalpack)"
    cp "$module" "{{out}}/$wasm"
    cp "$pack" "{{out}}/$piano"
    # A brotli copy beside the module, as dx makes for the page's own (the pack is compressed as it is).
    node -e 'const { readFileSync, writeFileSync } = require("fs"); const [, file] = process.argv; writeFileSync(file + ".br", require("zlib").brotliCompressSync(readFileSync(file)));' "{{out}}/$wasm"
    printf '{"module":"%s","piano":"%s"}\n' "$wasm" "$piano" > "{{out}}/sound.json"
    cp apps/keyflow/piano/NOTICE.txt licenses/CC-BY-3.0-Salamander-Grand-Piano.txt "{{out}}/piano/"

# Keyflow's web build served live with hot reload, on every interface (its sound
# into apps/keyflow/public/engine, as dx serves the crate's public/).
keyflow-serve port="8084":
    [ -f apps/keyflow/public/engine/media-decoder.wasm ] || just keyflow-engine-into apps/keyflow/public/engine
    cd apps/keyflow && dx serve --platform web -p keyflow-app --bin keyflow --addr 0.0.0.0 --port {{port}} --open false --hot-patch false

# All five.
web-apps: web-app-session web-app-ignition web-app-signal web-app-fasttrackstudio web-app-keyflow

# The three apps' bundles in headless Chrome: each opens on a set's
# Overview, Open goes into its view, each of its tabs shows; screenshots
# at a phone's and a desktop's width, no console errors.
web-apps-check:
    node tests/web/apps-check.mjs target/dx

# Those apps' service worker (apps/studio-web/web) in headless Chrome, on a made-up page: no bundle needed.
web-offline-check:
    node tests/web/offline-check.mjs

# FastTrackStudio's bundle in headless Chrome: Home, a set, Lineup, Send, a
# musician's page, a chart engraved, Play (`just web-app-fasttrackstudio` first).
web-check-fasttrackstudio:
    node tests/web/hub-check.mjs target/dx/fasttrackstudio/release/web/public

# The three apps opening a library as big as a real one (tens of thousands of
# folders: sample libraries, a song's Media and Backups), from a throwaway Drive
# node: each reaches the Overview in seconds, by a few dozen requests.
web-open-large:
    tests/web/open-large.sh target/dx

# An agent reaching a web app through the device relay (docs/mcp/devices.md):
# the relay, Ignition's web build in headless Chrome, `ignition mcp --relay`.
devices-check:
    cargo build -p ignition -p device-relay
    cd apps/ignition && dx build --platform web -p ignition
    node tests/web/device-check.mjs target/dx/ignition/debug/web/public target/debug/ignition target/debug/device-relay

# The page while working on it, the made-up library (`?fixture`).
web-serve: web-signal web-engine web-stage
    cd apps/studio-web && dx serve --platform web -p studio-web

# The bundle in headless Chrome: Home, a set, Chart, Lyrics following, a link, sign-in.
web-check:
    node tests/web/check.mjs target/dx/studio-web/release/web/public

# The same check against a throwaway Drive node on a spare port (18196):
# opens from it, then a setlist put from outside shows up live over /sync.
web-check-drive:
    tests/web/drive-fixture.sh target/dx/studio-web/release/web/public

# Signal's faces gallery: docs/signal/faces/<kind>.png, every block's
# algorithms' faces as the FX row draws them on desktop, iPad and iPhone
# (landscape and portrait). Draw again whenever a face or its binding changes.
signal-faces-gallery:
    OTEL_SDK_DISABLED=true cargo test -p signal-app --test integration -- --ignored blocks::gallery::draw_the_gallery

# Signal's block inventory (docs/signal/blocks.md, blocks.json, face-gaps.txt), written from the code.
signal-blocks:
    UPDATE_BLOCKS=1 OTEL_SDK_DISABLED=true cargo test -p signal-app --test integration blocks::

# Signal's pages gallery: every main page at desktop, iPad and iPhone sizes,
# 2×, drawn with the demo set and the factory rig, into docs/signal/pages.
# `just signal-pages-gallery --only perform,build --sizes 1194x834` for some.
signal-pages-gallery *args:
    python3 scripts/signal-pages-gallery.py {{args}}
