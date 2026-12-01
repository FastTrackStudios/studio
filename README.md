# Studio, rebuilt

![Three people on one project: Cody on the Studio theme editing drums, Ana on the Ableton stand-in, Sam on the Pro Tools stand-in at the arrangement and the mixer](docs/showcase/three-clients.gif)

*Three people in one session, each in their own window, theme and screenset: real windows drawn headless,
every step a pointer or a key through the views, each person's edits arriving in the others' windows.
Made by `just showcase-publish` from `apps/showcase/scripts/three-clients.styx`. A red line is a step the
UI can't do yet; an orange "via action" badge is one done by naming the action instead.*

This branch (`rewrite`) is Studio rebuilt on the FastTrackStudios Rust style guide:
the same functionality, far fewer lines, and a crate graph where an edit recompiles
what it touches. It started empty and shares no history with `main`.

- The plan: `proposals/studio/README.md` in `Codys-Wright/rust-best-practices`.
- The state of the work: `proposals/studio/REPORT.md` there (branch `studio-rewrite`).
- Work lands here from `rw/<task>` branches, only after their checks pass.

Nothing here replaces `main` until every item of the gate in the plan's
`ORCHESTRATION.md` is met.

## Showcase

Everything below is made by scripts, not by hand: `apps/showcase/README.md` says how, and
`just showcase-publish` makes it all again. The themes other than Studio are stand-ins until
the theme packs land.

### The arrangement

Every arrangement feature in order, one person (`apps/showcase/scripts/everything.styx`):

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

To come: the chart and chart editing, scripted the same way.

### Lighting

To come: Ignition, the lighting views, scripted the same way.

### Signal

To come: the live Signal views (the chain, its faces), scripted the same way.
