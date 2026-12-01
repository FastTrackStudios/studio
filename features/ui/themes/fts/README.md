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

Every spec 2 token is set (the pack's completeness and contrast test,
`theme`'s `packs` tests). The gallery below is made by `just gallery`.

## Licence

GPL-3.0-or-later.
