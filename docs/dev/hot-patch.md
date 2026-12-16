# Hot-patching the desktop apps under `dx serve`

Edit Rust or RSX in Session, Signal or Ignition and see it in the running
window in a second or two, with no rebuild or relaunch.

## Run it

```bash
just serve session          # or signal, ignition, studio
DX=/Volumes/dev-drive/tools/dx-430cfb5/bin/dx just serve session   # voyager
```

That is, from the app's folder:

```bash
RUSTC_WRAPPER="" RUST_LOG=warn dx serve --platform desktop -p session-app --bin session --hot-patch true
```

- **dx:** `dioxus 0.8.0-alpha.3 (430cfb5)`, the rev the workspace pins
  Dioxus to (`[patch.crates-io]` in the root `Cargo.toml`). Check with
  `dx --version`. Another dx (0.7.x, or the crates.io alpha) builds, but
  its devtools protocol doesn't match the app's, so nothing reloads. A
  matching dx needs a rustc new enough to build it. On voyager it is at
  `/Volumes/dev-drive/tools/dx-430cfb5/bin/dx`.
- **Which dx for what:** this one for `dx serve`. The dev shell's dx
  (`nix/dx.nix`: crates.io's alpha.3 with `dx-no-rustc-wrapper.patch`) is for
  `dx bundle`. Its patch, `DX_NO_RUSTC_WRAPPER=1`, lets kache cache a bundle's
  crates. It does nothing for hot-patching, which always needs dx's own
  wrapper.
- **kache is off for this one build** (`RUSTC_WRAPPER=""`), and on for every
  other build (tests, checks, bundles, CI). See "When the fat link fails"
  below. Under dx's wrapper, kache caches only the external dependencies
  anyway, so this costs little: one cold build of the dependencies in a
  fresh worktree (about 10 minutes on voyager), then incremental builds.
- In dx 0.8, hot-patching is on by default. `--hot-patch false` turns it
  off: just RSX hot reload and a rebuild for Rust edits.
- The first build makes a "fat" binary that patches can be linked against.
  From cold it takes about 10 minutes on voyager.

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
- **statics and thread-locals:** patched code gets its own copy of each.
  So a thread-local that one window writes and another reads (a pop-out
  handed what to show) is empty to the patched reader. Relaunch.
- **a hook added to a component that's already mounted:** the window
  panics ("Encountered panic"). Its hooks must stay in the same order
  while it lives.

## When the fat link fails

`Build failed: Failed to generate fat binary`, followed by about 1,100
undefined symbols: Rust's std (`__rdl_alloc`, `rust_begin_unwind`,
`Instant::checked_add`…) and vorbis's C functions (`_vorbis_info_init`, from
`vorbis_rs`).

- **What it was:** kache (`build.rustc-wrapper` in `~/.cargo/config.toml`).
  On voyager, 2026-12-15, every incremental `dx serve --hot-patch` build
  with kache on failed this way, five times. That includes one with no file
  edited during the build, and one after the `session` crate's incremental
  state was cleared. The first build with `RUSTC_WRAPPER=""` linked and
  launched (48 s). Cold builds, where kache had nothing to restore, also
  linked.
- **Why, exactly:** not traced yet. It may be how kache restores a
  dependency's artifacts, which would leave its native libraries off the
  link line dx records. A fix in kache or dx would let `dx serve` keep the
  dependency cache. Until then, `just serve` turns kache off.
- **Not the cause:** files saved while dx is building, which was this doc's
  first guess.

## A patch remounts the window's content

dx applies a patch, then Dioxus mounts the window's content again. Studio's
`Screen` is cached per window (`Screen::of`), so the remount finds the same
one, and it's built in the root scope, so its signals outlive the remount.
Before that, its signals belonged to whichever component built it first.
Every patch dropped them, and anything still holding the screen panicked on
its next read: the title bar, which the shell keeps, and background futures.
Keep long-lived state there, or in the root scope, not in a component that
can remount.

## When the window panics

A panicked window stays open, and the process keeps running. Stop it
before you relaunch (dx's `r`, or quit Session). Otherwise the new window
*joins* the old process's session as a collaborator ("Session — Me
(joined)").

## Its log

A debug build logs dioxus's signal warnings. One of them fired on every
performance report, because `Screen.perf` was owned by `Hosted` and written
from the root. That filled the log at about 100 MB in 20 minutes. `perf` is
now created in the root scope. If the log grows like that again, look for
`__copy_value_hoisted` in it: it names the signal and both scopes.
