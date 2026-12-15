# FastTrackStudio

A family of apps for preparing and playing a live show. **Session** holds the songs, the timeline and the tracks; **Ignition** plays the lights and **Signal** the rig against that same timeline. All join one shared session, each in its own domain and each able to run alone. A fourth app, **FastTrackStudio**, for teams, setlist planning and client reviews, is designed and not built yet.

Status: in development. One CalVer version for every app (`26.12.N`), Rust 1.99.1. This is the Studio rewrite, which became `main` on 2026-12-11; the old `main` is the `legacy` branch.

## The apps

| App | What it does | Runs on | Code | Web address |
|---|---|---|---|---|
| **Session** | the coordinator: setlists, songs, charts, the timeline and its playback, the mixer and editor; the show link the others follow | desktop, iOS, web | [`apps/session`](apps/session/README.md), web [`apps/session-web`](apps/session-web/README.md) | `session.fasttrackstudio.app` |
| **Ignition** | lights: each song's light show on its timeline, the busk, DMX out, the 3D stage; `ignition mcp` for agents | desktop, iOS, web | [`apps/ignition`](apps/ignition/README.md), web [`apps/ignition-web`](apps/ignition-web/README.md) | `ignition.fasttrackstudio.app` |
| **Signal** | the rig: profiles, patches and the live rig, patch changes following the song; loads inside Session like a plugin | desktop, iOS, web | [`apps/signal`](apps/signal/README.md), web [`apps/signal-web-app`](apps/signal-web-app/README.md) | `signal.fasttrackstudio.app` |
| **FastTrackStudio** | the organizational app: teams, events and setlist planning, shares, client mix reviews | web first, then desktop and iOS (designed) | [`apps/fasttrackstudio`](apps/fasttrackstudio/README.md) (web) | `app.fasttrackstudio.app` (landing: `fasttrackstudio.app`) |

Studio, the combined app (`apps/studio`, web at `/studio/`), is kept as the show's fallback, and Session, Ignition and Signal are thin binaries over its library until each has crates of its own. The three web builds are `apps/studio-web`'s shell launched as each app.

- **What each app is, and how they share one song document:** [`docs/apps.md`](docs/apps.md).
- **What every folder in `apps/` is** (apps, web builds, assemblies, engine, dev tools): [`apps/README.md`](apps/README.md).
- **Working in the repo, with the commands and rules:** [`AGENTS.md`](AGENTS.md).

## Run it

```sh
devenv shell -- just studio    # the combined app in a window (a session folder or a .rpp as argument)
devenv shell -- just engine    # the engine process, serving on 127.0.0.1:7410
```

The environment is the devenv shell (Rust 1.99.1, mold, kache); `.envrc` loads it through direnv. Each app's folder says how to build and bundle it; [`AGENTS.md`](AGENTS.md) has the table.

## Where the code is

- `apps/`: the binaries and the assemblies that wire them.
- `features/<area>/<feature>/<crate>`: the shared crates every app is built from (contracts, implementations, screens), in areas such as `session`, `lighting`, `signal`, `engine`, `ui`.
- `foundation/`: the contracts everything stands on (`time`, `processor`, `audio`, `dmx`, `midi`…).
- `docs/`: [`apps.md`](docs/apps.md), [`ignition/`](docs/ignition/README.md), [`signal/`](docs/signal/mcp.md), [`session/`](docs/session/mcp.md), [`mcp/`](docs/mcp/devices.md), [`web.md`](docs/web.md), [`telemetry.md`](docs/telemetry.md).
- `xtask/`: the one tool (`cargo xtask layout`, `cargo xtask new`).

## For coding agents

[`AGENTS.md`](AGENTS.md) is the entry: what is where, the commands, the crate layout rules and how a change lands. The `rust-style` skill is the style guide as a review; load it before writing Rust here.

## Following Ableton Live on another computer

The Ableton computer runs `studio-connect-ableton` once (one download, no Python:
[FRIEND-SETUP.md](features/session/transport-link/midi-sync/ableton/FRIEND-SETUP.md)), then
Studio connects to it by address:

```sh
studio connect-ableton 192.168.1.23   # studio do transport_link.connect_ableton host=192.168.1.23 [port=9001]
studio find-ableton                   # the Lives with Studio Link on this network
```

## Showcase

Everything below is made by scripts, not by hand: `apps/showcase/README.md` says how, and
`just showcase-publish` makes it all again. The looks are the theme packs' (`just themes` fetches
them).

![Three people on one project: one in the Studio look soloing from the track panel, one in the Ableton look adding, moving and deleting notes in the MIDI editor, one in the Pro Tools look at the mixer](docs/showcase/three-clients.gif)

*Three people in one session, each in their own window, theme and screenset: real windows drawn headless,
every step a pointer or a key through the views, each person's edits arriving in the others' windows.
Made by `just showcase-publish` from `apps/showcase/scripts/three-clients.styx`: 29 steps, all 29
through the UI. A red line is a step the UI can't do yet; an orange "via action" badge is one done by
naming the action instead.*

### The arrangement

Every arrangement feature in order, one person (`apps/showcase/scripts/everything.styx`): 64 steps,
all 64 through the UI, on the golden multitrack (generated audio, so every item has its waveform):

![everything](docs/showcase/everything.gif)

Step by step:

| | |
|---|---|
| Tracks, named | ![tracks](docs/showcase/steps/everything-tracks.gif) |
| Mute and solo | ![mute and solo](docs/showcase/steps/everything-mute-solo.gif) |
| Volume and pan on the track panel | ![volume and pan](docs/showcase/steps/everything-volume-pan.gif) |
| Tempo and time signatures | ![tempo](docs/showcase/steps/everything-tempo.gif) |
| Key and chords | ![key and chords](docs/showcase/steps/everything-key-chords.gif) |
| Audio: a file dragged in, a recording | ![audio](docs/showcase/steps/everything-audio.gif) |
| Drums: the template, takes, hits | ![drums](docs/showcase/steps/everything-drums.gif) |
| Comping | ![comp](docs/showcase/steps/everything-comp.gif) |
| Editing | ![edit](docs/showcase/steps/everything-edit.gif) |
| Automation | ![automation](docs/showcase/steps/everything-automation.gif) |

Every pointer gesture, one clip each, with what is held: [the interactions](docs/showcase/interactions/README.md).
Every view in every theme: [the gallery](docs/showcase/gallery/README.md).

### Charts

The chart, read from a music stand and edited where the song is (`apps/showcase/scripts/chart.styx`):
19 steps, all 19 through the UI. Cody plays "Morning Lantern" (a song made up for the tree) in the
Charts screenset and the chart follows, then types a chord on a bar, renames the chorus, puts a stop
on a beat, adds a bar and changes the words; Ana reads the same chart on a phone in the Music Stand
screenset and sees each edit arrive. The chart is the chart item's notated MIDI: the chart view, the
arrangement's chord band and the named `chart` actions all make the same edit to it.

![chart](docs/showcase/chart.gif)

Step by step:

| | |
|---|---|
| Playing: the chart follows | ![follow](docs/showcase/steps/chart-follow.gif) |
| A chord typed on a bar | ![chord](docs/showcase/steps/chart-chord.gif) |
| A section renamed | ![section](docs/showcase/steps/chart-section.gif) |
| A stop on a beat, a bar added | ![rhythm](docs/showcase/steps/chart-rhythm.gif) |
| The words under a bar | ![words](docs/showcase/steps/chart-words.gif) |

| On a tablet | On a phone, following playback | Over the arrangement, following playback |
|---|---|---|
| ![chart](docs/showcase/gallery/studio/chart.png) | ![phone](docs/showcase/gallery/studio/chart-on-a-phone-following-playback.png) | ![charts](docs/showcase/gallery/studio/chart-following-playback.png) |

Every gesture on the chart, one clip each: [the chart's interactions](docs/showcase/interactions/chart/README.md).

### Lighting

Ignition: a song's lights on its timeline, evaluated live (`apps/showcase/scripts/ignition.styx`):
13 steps, all 13 through the UI. The golden multitrack has a Lights track: a lighting item whose
clips play the show's cues on a made-up rig (eight pars, two moving heads). The stage draws every
fixture as the engine is sending it, read from the same DMX frames DMX out sends, nothing worked out
twice. As the song plays, Cody turns the red cue green, brings the pars down, places an amber hit at
the playhead, lengthens a fade, then takes the blue wash by hand (GO) over the timeline and lets it
go; Ana's stage, on her own screen, changes with his.

![ignition](docs/showcase/ignition.gif)

Step by step:

| | |
|---|---|
| Playing: the lights follow | ![follow](docs/showcase/steps/ignition-follow.gif) |
| A cue's colour, while it plays | ![colour](docs/showcase/steps/ignition-colour.gif) |
| A clip's level | ![level](docs/showcase/steps/ignition-level.gif) |
| A cue placed at the playhead | ![place](docs/showcase/steps/ignition-place.gif) |
| A clip's fade | ![fade](docs/showcase/steps/ignition-fade.gif) |
| The cue list by hand: GO, then release | ![hand](docs/showcase/steps/ignition-hand.gif) |

| The stage, following playback | The cue editor | Lighting on the timeline |
|---|---|---|
| ![stage](docs/showcase/gallery/studio/stage-following-playback.png) | ![cue editor](docs/showcase/gallery/studio/cue-editor.png) | ![timeline](docs/showcase/gallery/studio/lighting-on-the-timeline.png) |

Every lighting gesture, one clip each, and what isn't there yet and why:
[lighting's interactions](docs/showcase/interactions/lighting/README.md).

### Signal

A track's chain played live (`apps/showcase/scripts/signal.styx`): 11 steps, all 11 through the UI.
The live fixture's guitar track is armed and monitoring its input; the engine's inputs hear a riff
made up for the tree (plucked strings), the transport stopped. From an empty chain Cody loads the
clean rig (a made-up amp capture and cabinet) from the presets, adds a drive and drags it before the
amp, adds an echo and a reverb, turns the drive up and the echo's mix, kicks the echo off and on with
its footswitch, and saves the chain; Ana's window lists the saved preset. The meters between the
blocks and the spectrum are what the engine's taps hear, and the line above says how late the input
is heard.

![signal](docs/showcase/signal.gif)

| A chain played live | An amp head and its cabinet | A pedalboard |
|---|---|---|
| ![chain](docs/showcase/gallery/studio/a-chain-played-live.png) | ![amp](docs/showcase/gallery/studio/an-amp-head-and-its-cabinet.png) | ![board](docs/showcase/gallery/studio/a-pedalboard.png) |

Each processor draws its own face from its own parameter contract, in each form factor (a stomp
box, an amp head, a rack unit, a strip, a grid block), so the same face is in any chain and in the
mixer's insert. The faces themselves are a first pass, to be dialled in.

Every chain gesture, one clip each, and what isn't there yet and why:
[Signal's interactions](docs/showcase/interactions/signal/README.md).
