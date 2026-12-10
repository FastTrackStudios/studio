# One app: desktop Studio and the iPhone app as one crate

Owner, 2026-12-10: "instead of fighting this we should just make this a
single crate that uses platform features so that we know they are all fully
wired up to each other."

Until now the iPhone app (`apps/studio-ios`, ~6.8k lines) was a second app
that re-wired, by hand, what desktop Studio (`apps/studio`, ~21k lines)
already wires: Home's presses, the engine, the busk, the Session and Signal
pages. Each gap on the phone ("A session on its own isn't on the phone
yet", the effect library, light shows, the chart's playhead) was a place
where the copy had not caught up. Both apps already draw with
dioxus-native (Blitz), and desktop Studio already lays Home out as the
phone does when its window is phone-sized (`launcher_view::PHONE_WIDTH`,
`studio gallery --windowed`, `STUDIO_WINDOW_SIZE=402x874`). So the phone is
desktop Studio in a phone-sized window, plus what only a phone has.

## The map

What `apps/studio-ios/src` held, and where it goes.

**Duplicated desktop wiring: deleted, the desktop's used instead.**

| phone module | lines | the desktop's own |
|---|---|---|
| `app.rs` (Home's routing, `Does::*`) | 652 | `launcher::LauncherPanel`, `launcher::act` |
| `engine.rs` (the engine, the set player) | 729 | `hub::Hub` over `studio_engine::Engine`, `main::run` |
| `phone_pages.rs` (which page a tab shows, play presses) | 197 | `launcher::sheet_page`, `listen`, `toggle_guide`, `step_section` |
| `here.rs` (a "Screen" for the busk) | 354 | `screen::Screen` itself |
| `busk.rs` (`lights_busk.rs` ported "kept in step by hand") | 1362 | `lights_busk` |
| `session_views.rs` (Session, Mixer, FX, Editor) | 231 | `screen::ArrangementHere`, `MixerPanelHere`, `SignalPanelHere`, `MidiEditorPanel` |
| `rig.rs` (Signal's pages over the rig) | 175 | `launcher::HomeRig`, `signal_live` |
| `library.rs`, reading half (Home, sessions, running order, a song read) | ~450 | `launcher::home`, `sessions`, `session_facts`, `running_order`, `read_song` |
| `song_loader.rs` (songs read off the window's thread) | 258 | none yet: the desktop reads a song when it's shown (see "Left") |
| `opening.rs` (`--setlist`, `--tab`, `--song`) | 139 | `--setlist` + `STUDIO_LAUNCHER_AT` (`launcher::starting_at`) |

**Truly the phone's: kept, under `apps/studio/src/phone/`.**

| module | what |
|---|---|
| `phone::pacing` (was `main.rs`) | `FTS_MAX_FPS=120`, `FTS_NO_COMPOSITE`, `BLITZ_SAFE_AREA_BOTTOM=0`: Blitz's pacing (CADisplayLink) and the safe area |
| `phone::ios_scene` | the UIScene lifecycle iOS 27 requires |
| `phone::audio_session` | AVAudioSession, set before the engine opens the sound card |
| `phone::crash` | panics to `Documents/crash-*.txt`, sent as spans next launch; the collector from Info.plist |
| `phone::frames`, `phone::layout_log` | frame counters, the layout log in Documents |
| `phone::bundled` (was `library.rs`'s other half) | the show the app was built with, given to Documents; the made-up library |
| `phone::stage` (was `lights.rs`'s stage half) | the 3D stage drawn in this process (no second process on iOS), its Metal textures imported on the window's device |

**What desktop has that the phone lacked, and now has by construction:**
a session on its own (`Does::NewProject`, `Does::Open`, `Does::Project`,
the Sessions place, recents), the effect library and light-show items on
the desk, the live chart and lyrics with the playhead and in-place edits
(`screen::ChartSheet`), the song bar from the live session, folder locks,
the agent socket and `studio do`/MCP against the phone's own app (in the
simulator), reference mode, the stage routed from the engine by
`Hub::route_stage`.

## The layout

One app crate, `apps/studio` (package `studio`, binary `studio`):

```
apps/studio/
  Cargo.toml        features: window (desktop + phone), phone (phone shell)
  Dioxus.toml       desktop bundle ([bundle], [bundle.macos])
  ios/Dioxus.toml   the phone's bundle (identifier, [ios], [ios.plist]);
                    scripts/bundle/ios.sh points dx at it
  src/
    main.rs         one `run`; `phone::prepare` first when the feature is on
    launcher.rs …   the shared pages and presses, wired once
    stage_pane.rs   the stage: the stage-viz process on a desktop, the
                    in-process `phone::stage` with `phone`
    phone/          the phone-only parts above, small
```

- The `phone` feature turns the phone shell on: on iOS it is required
  (`compile_error!` without it); on a desktop `just studio-phone` runs it in
  a phone-sized window, which is how it's developed.
- Platform differences are `#[cfg(feature = "phone")]` (the shell) or
  `#[cfg(target_os = "ios")]` (UIKit, AVAudioSession), never a second copy of
  a page or a press.
- The engine runs in the app's process on both (it always did on the
  desktop: `Hub` holds it); windows reach it over the same carrier.
- `apps/studio-web` follows later: its own crate today (wasm, split chunks),
  it can become a `web` feature of the same crate once its storage (Drive)
  and engine glue are the desktop's. Nothing here blocks it: the phone
  module is a sibling, not a base the web must take.

## Left after this branch

- The phone's off-thread song reads (`song_loader`, rw/ios-open-fast): the
  desktop reads a song's chart when it's shown; a large set opens slower on
  the phone than on the old app until the desktop gets the same loader.
- The phone's link to a lights machine (`link.rs`, the Console's chip and
  connect sheet): the desktop's Ignition hosts that link, nothing drives
  another machine's yet. Kept out of this branch; Ignition on the phone
  busks locally, as it does by default.
- The made-up library's bench probes (`bench.rs`) and play probe.
</content>
</invoke>
