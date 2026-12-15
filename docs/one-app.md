# One app on every platform: desktop, iPhone and web, wired the same way

> **Superseded (2026-12-10):** Session, Ignition and Signal are separate
> apps again, each on desktop, web and mobile: `docs/apps.md`. The crate
> work below is the foundation it builds on.

Owner, 2026-12-10: "instead of fighting this we should just make this a
single crate that uses platform features so that we know they are all fully
wired up to each other." Then, the same day: not one big crate. Every
platform is wired the same way **with small crates**, following the crate
layout (`rust-best-practices/docs/content/getting-started/crate-layout.md`):
contracts, implementations, fakes, one assembly per app, thin binaries.

## Why

Desktop Studio (`apps/studio`, ~21k lines in one app crate), the iPhone app
(`apps/studio-ios`, ~6.8k) and the web app (`apps/studio-web`, ~3k) each
wired Home's presses, the engine, the busk and the Session/Signal pages on
their own. Each gap on the phone ("A session on its own isn't on the phone
yet", the effect library, light shows, the chart's playhead) and on the web
was a place where a copy hadn't caught up. And `apps/studio` at 21k lines
recompiles all of it for any change.

## The map: what each app held

**The phone's copies of desktop wiring** (gone on this branch; the phone
runs the desktop's):

| phone module | lines | the desktop's own |
|---|---|---|
| `app.rs` (Home's routing, `Does::*`) | 652 | `launcher::LauncherPanel`, `launcher::act` |
| `engine.rs` (the engine, the set player) | 729 | `hub::Hub` over `studio_engine::Engine` |
| `phone_pages.rs` (which page a tab shows, play presses) | 197 | `launcher::sheet_page`, `listen`, `toggle_guide`, `step_section` |
| `here.rs` (a "Screen" for the busk) | 354 | `screen::Screen` |
| `busk.rs` (`lights_busk.rs` ported, "kept in step by hand") | 1362 | `lights_busk` |
| `session_views.rs` (Session, Mixer, FX, Editor) | 231 | `screen::ArrangementHere`, `MixerPanelHere`, … |
| `rig.rs` (Signal's pages) | 175 | `launcher::HomeRig`, `signal_live` |
| `library.rs`, reading half | ~450 | `launcher::home`, `sessions`, `running_order`, `read_song` |
| `song_loader.rs` (songs read off the window's thread) | 258 | none yet (see "Left") |
| `opening.rs` | 139 | kept: the phone's launch arguments |

**Truly the phone's**: the frame pacing and safe area (env for Blitz), the
UIScene delegate, AVAudioSession, crash files, the layout log, the bundled
library, the 3D stage in this process.

**The web's copies** (`apps/studio-web`): `app.rs` (Home's routing again),
`library.rs` (Home read from Drive), `sheet.rs` (Chart/Lyrics), `engine.rs`
and `players.rs` (the set heard: an AudioWorklet engine), `session_view.rs`,
`signal.rs`, `lights.rs`. Truly the web's: the browser DOM renderer, Drive
storage, the AudioWorklet engine, wasm-split chunks (`split.rs`).

**What the desktop has that the phone lacked**: a session on its own
(`Does::NewProject`, `Open`, `Project`, the Sessions place, recents), the
effect library and light-show items on the desk, the live chart and lyrics
with the playhead and edits in place, the song bar from the live session,
the stage lit through `Hub::route_stage`, reference mode.

## The target layout

Shared behaviour lives in feature crates, wired against contracts, the same
code on every platform. What differs by platform is an implementation crate
behind a contract. Each app's assembly picks the implementations; each
binary is `main` and a platform bootstrap.

### Shared feature crates (one copy, every platform)

| crate | kind | from | holds |
|---|---|---|---|
| `features/places/launcher/launcher-home` | library | `launcher.rs` (home, sessions, session_facts, read_song, running_order, art_in), studio-web `library.rs` | Home read from a `setlist::SetlistStore` and a song's files: what every Home lists |
| `features/places/launcher/home-actions` | contract | `launcher::act`, `listen`, `toggle_guide`, `step_section`, studio-web `players.rs` | `trait HomeActions`: new project, open, play a setlist, listen, guide, section; errors as values |
| `features/places/launcher/launcher-panel` | ui | `LauncherPanel`, `sheet_page`, `HomeRig` | Home's routing and `Does::*`, over `HomeActions` from context |
| `features/lighting/busk/lights-busk` | ui | `lights_busk.rs` | the busk's glue, over a contract the engine's actions implement |
| `features/places/launcher/now-playing` | ui | `screen::SongProgress`, studio-web now-playing | the song bar and the now-playing row |
| `features/ui/workspace/studio-screen` | ui | `screen.rs` and its panels | the window's screen (the big one: moved last, in parts) |
| `features/engine/…/studio-hub` | impl | `hub.rs`, `sets.rs`, `opening.rs` | `HomeActions` (and the busk's contract) on `studio-engine`: desktop and phone |

### Platform contracts and implementations

| contract | desktop | iOS | web |
|---|---|---|---|
| `audio-session` (activate for playing / recording) | `audio-session-none` | `audio-session-ios` (AVAudioSession) | `audio-session-none` |
| window shell (app-shell's, external) | `app-shell-native` (Blitz) | `app-shell-native` + `window-scene-ios` (UIScene) | the browser DOM (`dioxus/web`) |
| frame pacing + safe area | library `platform-pacing` (Blitz's env, `foot_vars`) | same library, phone values | none (the browser paces) |
| storage: `setlist::SetlistStore` | `setlist-files` (Drive's folder on disk) | `setlist-files` over Documents + library `library-bundle` (the show the app was built with, the made-up library) | Drive over HTTP (`studio-web-assembly`) |
| engine: `HomeActions` | `studio-hub` (in process) | `studio-hub` (in process) | `studio-web-engine` (AudioWorklet) |
| 3D stage feed (a ui component given by the assembly) | `stage-feed-viewer` (the visualizer-3d process, frames imported) | `stage-feed-inprocess` (stage-3d in the app, Metal textures as they are) | `stage-feed-inprocess` (readback / WebGPU), later |
| crash reports | library `crash-report` (panics to a file, sent next launch) | same | the console |

Fakes: `audio-session-fake`, `home-actions-fake` (records presses; launcher-panel's tests run against it).

### Assemblies and binaries

```
apps/
  studio-assembly/      features desktop | ios: names every implementation above
  studio/               desktop binary: main + desktop bootstrap (thin, at the end)
  studio-ios/           iOS binary: main + phone bootstrap (prepare, scene)
  studio-web-assembly/  the web's implementations (Drive, the AudioWorklet engine)
  studio-web/           web binary: main (dioxus web) + wasm-split chunks
```

Recompiles: an edit in `lights-busk` rebuilds it, the screen crates above it,
the assemblies and the binaries, not the engine; an edit in
`audio-session-ios` rebuilds it, `studio-assembly` and `studio-ios`.
`cargo xtask layout` checks it; `layout-budget.txt` records the counts.

## Order (each step compiles; desktop tests green)

1. **Done** (b1711c0ea, 5e2b10886): the phone runs through the desktop's
   wiring (one Launcher, Hub, busk, pages); studio-ios's copies deleted;
   `Does::Open/Project/NewProject` work on the phone. Interim: the iOS app
   is `apps/studio` built with the `phone` feature (`scripts/bundle/ios.sh`,
   `--features phone`; the bundle id set after dx, as before), its
   bootstrap in `apps/studio/src/phone`.
2. **Done** (e0e01cc4f): the phone's platform parts in their crates:
   `audio-session` (+ `-ios`, `-none`, `-fake`), `crash-report`,
   `library-bundle`, `stage-feed-inprocess`; `studio-assembly` picks them.
3. **Done for the desktop and phone** (8db77e5b3): `launcher-home` out of
   `launcher.rs`, taking the setlist store and presets instead of the
   engine. studio-web's `library.rs` onto it: next (its reads go through
   Drive, so they want a contract first).
4. `home-actions` + `studio-hub`, then `launcher-panel`: the web's Home on
   the same panel, its engine behind `HomeActions`.
5. `lights-busk`, `now-playing`, then `studio-screen` in parts; the binaries
   thin, `apps/studio-ios` a binary of its own again.

Alongside:
- The stage feed (78b555426, be94019cf): rw/ios-stage-fps folded into
  `stage-feed-inprocess`: a drag moves the camera (`hand.rs`), each picture
  wakes the page and draws a frame (made 60 / shown 60 a second, from 1,
  measured headless on battleship), `STUDIO_STAGE_FPS=1` says the rate.
- The phone's whole-window recital as a desktop test
  (`cargo test -p studio --features showcase --lib phone::`, 0a6b29dc5).

## Left

- The web (steps 3-4 for studio-web): not started. `dx bundle` for web and
  studio-web's tests were not touched by this branch.
- The phone's off-thread song reads (`song_loader`): the desktop reads a
  song's chart when it's shown; a large set opens slower on the phone until
  `launcher-home` gets the loader.
- The phone driving another machine's Ignition (`link.rs`, the connect
  sheet): not ported; the phone busks locally, its default.
- `--listen` at launch, the bench probes (`bench.rs`), the play probe.
- The stage feed's rate on a real iPhone: measured on Linux (60/60) and in
  the simulator (shown equals made; the simulator's GPU makes ~1/s), not on
  a device.
