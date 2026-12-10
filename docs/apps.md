# Three apps, three platforms: Session, Ignition, Signal

Owner, 2026-12-10: Session, Signal and Ignition become separate apps again,
in this repo, built independently: "instead of needing a single super app,
we will have coordinated applications in different domains that work
together". Each ships on desktop, the web and mobile (iOS; Android later).
This replaces the one-app target of `docs/one-app.md`; the crate work done
for it (feature crates, platform implementations, assemblies, thin
binaries) is the foundation, only the app boundaries change.

## The family

| app | its domain | holds |
|---|---|---|
| **Session** | the song, its timeline and sync; the coordinator | setlists, songs, sessions (tracks, timeline, structure), transport, sync across devices, the device map |
| **Ignition** | lights | each song's light shows (`<song>/Ignition/<show>.ignition`, the sidecar its session names with `light-show "…"`), the desk, the busk, DMX out, the 3D stage |
| **Signal** | the rig | profiles, patches, the live rig; inside Session it loads like a plugin |

**Every app plays the whole timeline.** All three read a song's session for
its structure (sections, bars and beats, the tempo map, markers) and run
their own timeline playback, locked to the coordinator's position. Ignition
plays its show against that timeline, Signal its patch changes; neither is a
thin receiver of cues. Only Session plays the tracks: Ignition and Signal
load no track audio.

## The coordination contract

One contract crate, `features/session/coordination/show-feed` (contract,
`no_std`), so the coordinator can change without the domain apps noticing:

- **Session publishes** the setlist and the song open (`setlist::SetlistId`,
  `EntryId`, the song's session folder), the position
  (`show-position::ShowPosition`: song, seconds, playing, and *when*, in the
  sender's clock, projected to now on arrival), the tempo map and section
  starts as the session has them (so a domain app that has the session
  agrees on bars and beats), and the device map (which device holds Tracks,
  Lights, Signal).
- **A domain app sends back** its health (the lock, the round trip), what it
  holds (Lights · Signal), and its own summary (Ignition: the busk's look,
  energy, Live/Queued/Blind; Signal: the profile and patch playing). It
  never moves Session's transport except through Session's own actions
  (`ShowAction`), as a controller.
- **Service:** `trait ShowFeed` (`#[architect::service(fake)]`): the latest
  [`ShowPosition`], the song open, and a subscription; `send(Report)`.

Implementations, chosen by each app's assembly:

| implementation | feeds from | for |
|---|---|---|
| `show-feed-ableton` | Ableton Live through Studio Link (`transport-link`, `ableton-remote`, `midi-sync::osc`), as Follow does today | Saturday's Ignition; any app following Live |
| `show-feed-session` | the Session app over the session's carrier (`session-link`, `lan-carrier`) | the family together |
| `show-feed-local` | the app's own transport (no coordinator) | standalone rehearsal |
| `show-feed-fake` | a test's positions | every domain app's tests |

Existing links keep their jobs: `ignition-link` (DeskHost/DeskLink) is how
a controller drives an Ignition app's busk from another device;
`signal-rig-link` is how Session reaches a rig in another process or on
another machine.

**Signal inside Session** is a compiled-in module, not dynamic loading: its
UI crates (`signal-view`, `signal-live-view`) mount as a page of Session,
its engine (`signal-engine`) runs as a processor on Session's audio graph
(as `signal_live.rs` does today). Built alone, the same crates are the
Signal app; on another machine, Session reaches it over `signal-rig-link`.
Dynamic loading would buy nothing iOS and the web could use.

## The layout: 3 apps × 3 platforms

Nothing is desktop-only by structure: every app is a ui crate (its pages and
routing) over contracts, an assembly with a feature per platform naming the
implementations, and one thin binary package whose platform is a feature.

```
features/<area>/…                         shared feature crates (contracts, libraries, ui, impls)
features/session/coordination/show-feed   the coordination contract (+ -ableton, -session, -local, -fake)
features/places/session-app               ui: Session's pages and routing (from apps/studio's launcher, screen)
features/lighting/ignition/ignition-app   ui: Ignition's pages and routing (Console, Looks, FX, Rig, stage feed slot)
features/signal/signal-app                ui: Signal's pages (profiles, rig, switches, tuner)

apps/session-assembly   features desktop | mobile | web: the engine, storage, stage feed, audio session, show-feed
apps/ignition-assembly  features desktop | mobile | web
apps/signal-assembly    features desktop | mobile | web
apps/session            thin binary: `main` per platform (cfg), Dioxus.toml (bundle ids, macOS/iOS/web sections)
apps/ignition           thin binary
apps/signal             thin binary
```

Per platform, what each assembly names:

| contract | desktop | mobile (iOS; Android later) | web |
|---|---|---|---|
| window shell | `app-shell-native` (Blitz) | `app-shell-native` + `window-scene-ios` | the DOM (`dioxus/web`), wasm-split |
| timeline playback + lighting engine | `studio-engine` (native, real time; `Output::Null` for Ignition and Signal) | the same, in process | `studio-web-engine` (AudioWorklet clock) |
| storage (`setlist::SetlistStore`, a song's files) | `setlist-files` | `setlist-files` over Documents + `library-bundle` | Drive over HTTP |
| DMX out (Ignition) | `dmx-artnet` (sACN, Art-Net, USB) | `dmx-artnet` (sACN), a backup holder | none: drives a lights machine over `ignition-link` |
| 3D stage feed (Ignition) | `stage-feed-viewer` (stage-viz process) | `stage-feed-inprocess` (Metal textures) | `stage-feed-inprocess` (WebGPU), later |
| show feed | `-ableton` / `-session` / `-local` | `-session` / `-local` | `-session` |
| audio session | `audio-session-none` | `audio-session-ios` | `audio-session-none` |
| crash reports | `crash-report` | `crash-report` | the console |

Builds: `dx bundle` from each binary's folder with `--features desktop |
mobile | web` (`scripts/bundle/<app>-<platform>.sh` add what dx doesn't:
signing, notarizing, resources iOS can't take). Bundle ids:
`app.fasttrackstudio.{session,ignition,signal}` (+ `.mac` on macOS, as
Studio's). `cargo xtask layout` checks each crate's kind; an app depends on
assemblies, ui, libraries and contracts, never on another app.

## Where it stands, and the order

**Now (rw/apps-split):** everything still lives in `apps/studio`'s library
(the combined Studio, kept as the show's fallback). The Ignition app for
Saturday (2026-12-12) is a thin binary over that library with Ignition's
launch profile (`studio::launch::main_as(Product::Ignition)`): the recital's
sessions and sidecars loaded, no track audio (`--null`, reference mode), its
timeline locked to Ableton through the link (show-feed-ableton's job,
today the engine's `transport_link`), the busk, sACN, the stage, the lights
link. Its one layout exception, `ignition → studio` (app on app), is the
transition, listed by `cargo xtask layout`.

The Session app is the same kind of binary (`apps/session`, package
`session-app` since the contract crate is `session`; `Product::Session`):
every place but the rigs, the pill's Overview and Session sets, track
audio, and the **show link** hosted (`features/session/transport-link/show-link`,
the first cut of `show-feed-session`). Session publishes a `Cue` (the
setlist entry and a `ShowPosition` stamped in its clock) on a change, at
most every 20 ms, and every 250 ms regardless, over a `lan-carrier` relay
on `STUDIO_SHOW_PORT` (47711) behind `<data>/studio/show-link.pass`.
Ignition started with `--follow-session <host>[:port]` (`--session-pass`,
or `STUDIO_SHOW_PASS`, else this machine's pass) dials it, keeps the
clock offset from its pings, and steers its own engine with
`show_link::steer`: the song first, then play or stop, a seek when out by
more than 40 ms playing or 5 ms stopped. It replaces `--follow-ableton`
for that launch. `apps/session/tests/follow.rs` runs both headless on the
recital (each with its own library copy: a song open in one holds its
history's lock).

Order:
1. Ignition desktop app (Saturday): runs headless in tests (the recital
   opened, Ableton's position followed, the show lit from its sidecar, a
   busk press, sACN on the universe), a notarized macOS bundle from
   airlock, staged on Voyager beside Studio (`studio-builds/ignition-<commit>`,
   `~/Desktop/Ignition Recital.command`), never installed over Studio.
2. `show-feed` (contract, `-ableton`, `-fake`) out of the engine's
   transport link; Ignition's pages into `ignition-app`, its assembly
   `ignition-assembly`; the `ignition → studio` dependency gone.
3. Session as its app (`session-app`, `session-assembly`, `apps/session`),
   `show-feed-session`; then Signal (`signal-app`, inside Session as a page).
4. Mobile: iOS Ignition first (the phone's in-process stage, the lights
   link), then Session and Signal; web for each from its assembly's `web`
   feature (studio-web's Drive and AudioWorklet engine become
   `session-assembly`'s web implementations).
