# Hot-patching the desktop apps under `dx serve`

Edit Rust or RSX in Session, Signal or Ignition and see it in the running
window in a second or two, with no rebuild or relaunch.

## Run it

```bash
just serve session          # or signal, ignition, studio
DX=/Volumes/dev-drive/tools/dx-430cfb5/bin/dx just serve session   # voyager
DX=/run/media/Development/tools/dx-430cfb5/bin/dx just keyflow-dev <charts>   # battleship
```

That is, from the app's folder:

```bash
RUSTC_WRAPPER="" dx serve --platform desktop -p session-app --bin session --hot-patch true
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
- **statics and thread-locals that already hold a value.**

## A thread-local in the binary breaks the patch

A patch links the binary's own code as a shared object, where a
`thread_local!` declared in the binary crate can't be reached: the patch
fails with mold's `relocation R_X86_64_TPOFF32 against … can not be used
when making a shared object` (Keyflow's launch hand-off, 2026-12-18). Hand
`main`'s values to the window through a plain `static` (a `Mutex` or
`OnceLock`) instead; a thread-local in a library crate is fine.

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

## Its log

A debug build logs dioxus's signal warnings. One of them fired on every
performance report, because `Screen.perf` was owned by `Hosted` and written
from the root. That filled the log at about 100 MB in 20 minutes. `perf` is
now created in the root scope. If the log grows like that again, look for
`__copy_value_hoisted` in it: it names the signal and both scopes.

## Session

`just session-dev` (`just serve session`). Like Signal, Session is a Blitz
window, so it is served with `--renderer native`.

- **Which dx on Linux:** inside the dev shell, `dx` is the bundling one
  (`dioxus 0.8.0-alpha.3 (cb27832)`), whose devtools don't match the app's.
  Name the pinned one: `DX=$(readlink -f ~/.nix-profile/bin/dx) just
  session-dev` on battleship.
- **Started from a background job** (an agent's, a systemd unit), the window
  needs the desktop's `WAYLAND_DISPLAY` and `DISPLAY` set, or blitz-shell
  panics with "neither WAYLAND_DISPLAY nor WAYLAND_SOCKET nor DISPLAY is set".
- **Measured on battleship, 2026-12-16:** cold fat build 4 min 23 s; a Rust
  edit in `title_bar.rs` hot-patched in 1.0 s; a relaunch after an edit to
  `screen.rs` 25 s.
- **The window froze every few seconds** when the dock's screensets and form
  class were owned by `App`'s scope: the title bar reads them from outside
  it, so dioxus printed a long warning on every render (14 MB in 90 s). They
  are now owned by the root, as `perf` is (#1402).

## Signal

Signal's window opens through `dioxus_native::launch_cfg_with_props`, not
app-shell, and that launcher connects to dx itself (dioxus-native's
`hot-reload` feature, on in the workspace). So nothing in the app changes;
only how it is served:

```bash
just signal-dev        # the desktop window, hot-patched (`just serve signal`)
just signal-serve      # the web build, hot reload, on every interface at :8081
```

- **`--renderer native`.** Signal is a Blitz window. With dx's default for
  `--platform desktop` (the webview), the build pulls in webview crates, and
  on Linux `libdbus-sys` fails for want of `dbus-1`. `just serve signal`
  passes it.
- **Linux: the window's libraries.** winit loads Wayland, X11 and Vulkan at
  run time (`NoWaylandLib` otherwise). `just serve` puts
  `STUDIO_WINDOW_LIBRARY_PATH` (devenv.nix) on `LD_LIBRARY_PATH` as every
  other window recipe does; dx's app inherits it.
- **Measured on battleship (Linux), 2026-12-16:** a Rust edit in
  `signal-live-view`'s `switches.rs` hot-patched into the open window in
  2.4 s. A change to a component's starting state (the view it opens on)
  needed a relaunch: about 40 s incremental. The first fat build is cold
  (about 5 minutes there).
- **A home of its own.** Signal's home is `$HOME`'s. To iterate without
  touching a player's real Signal (its profiles, its sound card), run it
  with `HOME` pointed at a folder holding the demo set (`apps/signal/demo`)
  and `CARGO_HOME` kept at the real one. Nothing loads the sound card
  until Load is pressed. Faces: `SIGNAL_FRAME_DIR` at a generated set, for
  example `apps/signal/public/signal` after `just signal-serve`'s first run.
- **Rust hot-patching on the web** fails at the fat link (a C dependency's
  `__multc3`), so `just signal-serve` runs with `--hot-patch false`: RSX
  reloads in place, Rust edits rebuild.
