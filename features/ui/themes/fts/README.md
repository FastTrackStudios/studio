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

Drawn by the views themselves on the view bench's song (`just theme-gallery`); regenerate it rather than editing it.

<img src="gallery/console/playing.png" width="480" alt="Console: the song playing">

| | Console (`console`) |
|---|---|
| **Track panel**<br>Folders, track numbers and names, mute, solo, arm, the input and FX fields, a selected track | <a href="gallery/console/tcp.png"><img src="gallery/console/tcp.png" width="344" alt="Track panel, console"></a> |
| **Arrangement**<br>The whole song: ruler, regions and markers, items, the edit cursor, a selected item | <a href="gallery/console/arrangement.png"><img src="gallery/console/arrangement.png" width="640" alt="Arrangement, console"></a> |
| **Arrangement, automation**<br>The bass's volume and pan envelopes, each in its own lane under the track | <a href="gallery/console/arrangement-automation.png"><img src="gallery/console/arrangement-automation.png" width="640" alt="Arrangement, automation, console"></a> |
| **Arrangement, comping lanes**<br>The vocal's two takes on its lanes and the comp's areas outlined across them (the view draws the lanes in the track's row for now) | <a href="gallery/console/arrangement-comping.png"><img src="gallery/console/arrangement-comping.png" width="640" alt="Arrangement, comping lanes, console"></a> |
| **Mixer**<br>Every strip: folders, faders, pans, meters, the FX slots, names and numbers | <a href="gallery/console/mixer.png"><img src="gallery/console/mixer.png" width="640" alt="Mixer, console"></a> |
| **Transport and progress**<br>The transport bar over the song's progress bar: sections, what has played, tempo and meter | <a href="gallery/console/transport.png"><img src="gallery/console/transport.png" width="640" alt="Transport and progress, console"></a> |
| **Arrangement, phone**<br>The arrangement at a phone's width | <a href="gallery/console/arrangement-phone.png"><img src="gallery/console/arrangement-phone.png" width="390" alt="Arrangement, phone, console"></a> |

**Sizes.** Each still is drawn at its window's size and shown at half that side by side (whole when a pack has one theme); click one for full size:

- `tcp.png`: 344×480, at most 37 KiB
- `arrangement.png`: 960×540, at most 69 KiB
- `arrangement-automation.png`: 960×540, at most 63 KiB
- `arrangement-comping.png`: 960×440, at most 55 KiB
- `mixer.png`: 960×540, at most 30 KiB
- `transport.png`: 960×380, at most 22 KiB
- `arrangement-phone.png`: 390×844, at most 71 KiB
- `playing.png`: 480×270, 16 frames at 4 a second (an animated PNG), at most 356 KiB

**Not drawn yet** (the old gallery had them):

- The MIDI editor (drum lanes, piano roll, controller lanes, a sung take, stacked lanes, its menu): the rewrite has its view model (whose hues are this pack's tokens) and no editor view yet.
- The FX view's mix phases and macros: no FX view yet.
- The mixer's inserts and Signal rack units, live (performance) strips, meters frozen at chosen levels: the mixer draws its own strip; a pack's Frame pages (`mcp.strip`, `rack.unit`) aren't drawn by the views yet, nor a meter held at a level.
- Track states one by one (solo-safe, polarity, FX bypassed or missing, several selected): the bench's song has no such tracks yet.
- The ruler across tempo and meter changes: the ruler is spaced by the first tempo.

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
