# FastTrackStudio theme (`fts`)

Studio's own look, and its default: the **console** theme, a near-black,
zinc-grey console with a sky-blue accent. It covers every area the app
draws: the track panel, the arrangement (rows, grid, ruler, items and
waveforms, automation and comping lanes), the mixer (strips, faders,
meters, the FX rack and rails), the MIDI editor (keys, rows, grid, notes by
pitch class, kit pieces, controller lanes, strings and bands), and the
transport and progress bars.

The pack is this folder. It's data a person can read and edit, built into
the app by the `fts-theme` crate around it (`src/lib.rs` carries the files'
text; nothing in it is a colour).

<!-- gallery -->
## Gallery

Every picture is drawn by Studio's own views (the showcase: `just theme-gallery <this folder>` in a Studio checkout); regenerate rather than edit.

<p align="center"><img src="gallery/studio/arrangement.png" width="960" alt="The arrangement, Console"></p>

### Track panel (TCP)

| Console |
|---|
| <a href="gallery/studio/tcp.png"><img src="gallery/studio/tcp.png" width="960" alt="Track panel, Console"></a> |

### Arrangement

**Arrangement**

| Console |
|---|
| <a href="gallery/studio/arrangement.png"><img src="gallery/studio/arrangement.png" width="960" alt="Arrangement, Console"></a> |

**Arrangement with automation**

| Console |
|---|
| <a href="gallery/studio/arrangement-with-automation.png"><img src="gallery/studio/arrangement-with-automation.png" width="960" alt="Arrangement with automation, Console"></a> |

**Arrangement with comping lanes**

| Console |
|---|
| <a href="gallery/studio/arrangement-with-comping-lanes.png"><img src="gallery/studio/arrangement-with-comping-lanes.png" width="960" alt="Arrangement with comping lanes, Console"></a> |

**Arrangement with tempo and time signature changes**

| Console |
|---|
| <a href="gallery/studio/arrangement-with-tempo-and-time-signature-changes.png"><img src="gallery/studio/arrangement-with-tempo-and-time-signature-changes.png" width="960" alt="Arrangement with tempo and time signature changes, Console"></a> |

### Mixer

| Console |
|---|
| <a href="gallery/studio/mixer.png"><img src="gallery/studio/mixer.png" width="960" alt="Mixer, Console"></a> |

### MIDI editor

| Console |
|---|
| <a href="gallery/studio/midi-editor.png"><img src="gallery/studio/midi-editor.png" width="960" alt="Midi editor, Console"></a> |

### Transport and progress bar

| Console |
|---|
| <a href="gallery/studio/transport-and-progress.png"><img src="gallery/studio/transport-and-progress.png" width="960" alt="Transport and progress, Console"></a> |

### Arrangement, gesture by gesture

*Not yet:* the showcase's clip of each gesture, in this pack's themes.

**Sizes.** Each still is drawn at the size below and shown at 960 px wide (click for full size):

- `tcp.png`: 343×644, at most 46 KiB
- `arrangement.png`: 1280×800, at most 102 KiB
- `arrangement-with-automation.png`: 1280×800, at most 91 KiB
- `arrangement-with-comping-lanes.png`: 937×71, at most 3 KiB
- `arrangement-with-tempo-and-time-signature-changes.png`: 1280×800, at most 104 KiB
- `mixer.png`: 1280×800, at most 36 KiB
- `midi-editor.png`: 1280×800, at most 29 KiB
- `transport-and-progress.png`: 1280×360, at most 12 KiB

<!-- /gallery -->
## What's in it

| File | What it holds | Used by |
|---|---|---|
| `pack.styx` | the pack's name, its one theme (`console`), its layers and mode; `spec 2` | the loader |
| `themes/console/tokens.frame` | every token of the spec: colours, type, spacing, radii, track-colour rules, each area's colours | every view |
| `themes/console/controls.frame` | the shared controls as components: `mute`, `solo`, `arm`, `monitor`, `phase`, `pan`, `volume`, `fx`, `routing` | track panel, mixer |
| `themes/console/tcp.frame` | `tcp.row`, a track panel row | arrangement |
| `themes/console/strip.frame` | `mcp.strip`, `mcp.rackback`, `mcp.step`: a mixer strip | mixer |
| `themes/console/rack.frame`, `rails.frame` | the FX rack's units and the mixer's rails | mixer |
| `themes/console/editor.frame` | the MIDI editor's bar, keys, lanes and ruler | MIDI editor |

It has no vector assets (`vectors/`): its controls are drawn by the views
and by the pages above.

## How a theme is read

A theme is Frame documents layered base first: each layer replaces the
tokens, components and pages of the ones before it, by name. The app reads
the tokens into one typed value (`theme::look::Look`) and every view draws
from it. A token a pack leaves out falls back as the spec says
(`text.dim` for `tcp.index`, `accent` for `comp.active`, …), and past that
to this pack's, so a pack written for spec 1 still draws every area.

## Choosing a theme while Studio runs

The workspace's action (from the command line, MCP or a key):

```text
workspace.set_theme {"theme": {"pack": "ableton", "theme": "ableton-light"}}
workspace.set_theme {}                     # back to this one, the default
```

## Adding a pack of your own

A pack is a folder with a `pack.styx` and a `themes/` folder. Put it in the
themes directory and choose it by its name:

- the themes directory is `<data dir>/studio/Themes` (`~/Library/Application
  Support/studio/Themes` on macOS, `~/.local/share/studio/Themes` on
  Linux), or wherever the config file's `themes` or `STUDIO_THEMES` says
  (`features/setlists/shared/studio-config`);
- the folder is named after the pack (`mine`) or as its repository
  (`studio-mine-theme`);
- `workspace.set_theme {"theme": {"pack": "mine"}}`.

Start from a copy of `themes/console`, or write only the files you want to
differ and list this pack's folder as the first layer. A pack that can't be
read leaves the window as it was and says which file and token is at fault.

## Status

Every spec 2 token is set, its text is readable on its grounds, its track
colours are told apart and its meter runs green to red: `theme::audit`'s
test holds it to that. The gallery at the top is made by `just theme-gallery`.

## Licence

GPL-3.0-or-later.
