# Hot-patching the desktop apps under `dx serve`

Edit Rust or RSX in Session, Signal or Ignition and see it in the running
window in a second or two, with no rebuild or relaunch.

## Run it

From the app's folder (here Session; Signal and Ignition the same, with
their package):

```bash
cd apps/session
CARGO_TARGET_DIR=<checkout>/target \
  dx serve --platform desktop -p session-app --hot-patch --interactive false
```

- **dx:** `dioxus 0.8.0-alpha.3 (430cfb5)`, the rev the workspace pins
  Dioxus to (`[patch.crates-io]` in the root `Cargo.toml`). Check with
  `dx --version`. Another dx (0.7.x, or the crates.io alpha) builds, but
  its devtools protocol doesn't match the app's, so nothing reloads. A
  matching dx needs a rustc new enough to build it. On voyager it is at
  `/Volumes/dev-drive/tools/dx-430cfb5/bin/dx`.
- `--interactive false` lets dx run in the background with its output in
  a log. The first build makes a "fat" binary that patches can be linked
  against. From cold it takes about 10 minutes on voyager.

## What it needs (already on main)

- **app-shell's launch connects to dx.** Studio's window doesn't go
  through `dioxus::launch`: `app_shell_native::launch` opens it so that it
  can have pop-out windows, its own title bar and the control socket. Until
  app-shell `64bb8ea`, that launcher never called
  `dioxus_devtools::connect`, so dx said `Ignoring hotpatch since there is
  no ASLR reference. Is the client connected?` and `No clients to
  hotreload`. With app-shell-native's `hot-reload` feature (on in
  `apps/studio`'s `window` feature) and a debug build, the main window
  takes dx's messages through dioxus-native, as `dioxus::launch` would.
  Pop-out windows take patched code the next time they render.
- **One dioxus-core.** `dioxus-devtools` is patched to the same git rev as
  `dioxus`. Without that, crates.io's copy of `dioxus-devtools` brings a
  second `dioxus-core` into the build.

## What reloads, and how fast

| edit | what happens | measured |
|---|---|---|
| Rust in a component, a function it calls, or paint code (e.g. `apps/studio/src/screen.rs`) | dx compiles a patch and the window jumps to the new code on its next render | about 1.3 s (`screen.rs`), 1.2 s (engine-assembly's `midi.rs`), 4.1 s (`timeline-view`'s `tcp.rs`) |
| RSX only (markup, styles, text) | sent as a template change, with no compile | not timed separately |
| Frame's drawing (Rust, run on every paint) | the same Rust patch, seen on the next repaint | not checked separately |

## What needs a relaunch

dx rebuilds and relaunches by itself for these, or press `r`:

- **a struct's layout changes**, e.g. a new field on `Screen`: a patch
  can't move memory that's already live.
- **code that has already run and won't run again**: `Screen`'s
  initialisers, `main`, anything done once at start. The patch applies, but
  you only see it after a relaunch.
- **`Cargo.toml` changes**: dependencies, features, a new crate.
- **statics and thread-locals that already hold a value.**

## When the fat link fails

The first `dx serve` restarted after a code change failed with
`Failed to generate fat binary`, followed by about 1,100 undefined symbols:
Rust's std (`__rdl_alloc`, `rust_begin_unwind`, `Instant::checked_add`…)
and vorbis's C functions (`_vorbis_info_init`, from `vorbis_rs`).

- **What fixed it:** stop dx and run the same command again, without
  editing any files until the window opens. That run linked and has been
  patching since.
- **What it looked like:** source files had been saved while dx was still
  making the fat binary. The fat link used a partial set of objects, with
  std's and vorbis's archives missing from the line.
- **Not yet known:** this hasn't been traced in dx. If it comes back
  without any edit during the build, note the dx version and the exact
  `ld` line (`v` in dx's interactive mode shows it) on the issue.

## Its log

A debug build logs dioxus's signal warnings. One of them fired on every
performance report, because `Screen.perf` was owned by `Hosted` and written
from the root. That filled the log at about 100 MB in 20 minutes. `perf` is
now created in the root scope. If the log grows like that again, look for
`__copy_value_hoisted` in it: it names the signal and both scopes.
