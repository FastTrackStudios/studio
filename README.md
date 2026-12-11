# Studio, rebuilt

![Three people on one project: Cody in the Studio look soloing from the track panel, Ana in the Ableton look adding, moving and deleting notes in the MIDI editor, Sam in the Pro Tools look at the mixer](docs/showcase/three-clients.gif)

*Three people in one session, each in their own window, theme and screenset: real windows drawn headless,
every step a pointer or a key through the views, each person's edits arriving in the others' windows.
Made by `just showcase-publish` from `apps/showcase/scripts/three-clients.styx`: 29 steps, all 29
through the UI. A red line is a step the UI can't do yet; an orange "via action" badge is one done by
naming the action instead.*

This branch (`rewrite`) is Studio rebuilt on the FastTrackStudios Rust style guide:
the same functionality, far fewer lines, and a crate graph where an edit recompiles
what it touches. It started empty and shares no history with `main`.

- The plan: `proposals/studio/README.md` in `Codys-Wright/rust-best-practices`.
- The state of the work: `proposals/studio/REPORT.md` there (branch `studio-rewrite`).
- Work lands here from `rw/<task>` branches, only after their checks pass.

Nothing here replaces `main` until every item of the gate in the plan's
`ORCHESTRATION.md` is met.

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
