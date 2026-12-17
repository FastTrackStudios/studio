# Ignition's MCP server: an agent programming lights

`ignition mcp` is Ignition's own MCP server: everything an agent needs to
program a song's light show, make effects and looks, and change a
pre-programmed song, against the real show data. It is Studio's server
(`features/control/agents/studio-mcp`) with Ignition's profile
(`studio_mcp::IGNITION`): Ignition's name and instructions, the lighting
tool sets, and a prompt for each job below. Back to
[the guide](README.md).

## Register it

Claude Code, on a machine where Ignition is running:

```sh
claude mcp add ignition -- ignition mcp
```

| Machine | Command |
|---|---|
| Voyager (the installed app) | `claude mcp add ignition -- /Applications/Ignition.app/Contents/MacOS/ignition mcp` |
| battleship (a build) | `claude mcp add ignition -- /run/media/Development/<worktree>/target/debug/ignition mcp` (`cargo build -p ignition`) |
| No Ignition open (a library folder) | `claude mcp add ignition -- ignition mcp --library <folder> --setlist recital` |

- **Which app it attaches to.** The newest running *Ignition* for this user,
  found by its control socket's card (`app: "Ignition"`). A Studio or a
  Session running beside it on the same Mac is never chosen; `--socket
  <path>` names one exactly. None running: it says which apps are, and
  `--start` starts a headless Ignition (left running for the next).
- **`--library <folder>`**: a headless Ignition of the server's own over a
  library (`<folder>/Songs`, `<folder>/Setlists`), on its own clock, stopped
  when the server ends. Work on a copy of the show this way, never on the
  owner's live library.
- `--tools a,b` chooses the sets offered from the start; `--http
  127.0.0.1:<port>` serves streamable HTTP instead of stdio.

## What it offers

| Set | Holds | Offered at the start |
|---|---|---|
| `ignition` | `lighting_setlist` (the set's songs, which are lit and by which show), `studio_use_song`, the setlist and project reads, play, stop, seek, undo, redo, save | yes |
| `lighting` | the lens (`lighting_song`, `lighting_show_of_song`, `lighting_shows`, `lighting_rig`, `lighting_palettes`, `lighting_place`, `lighting_change`, `lighting_check`, `lighting_picture`, …), palettes and schemes, the desk and its looks, lighting items, the effect library | yes |
| `lighting_rig` | fixtures and the patch, venues imported, safety, DMX outputs, the cue list by hand | no: `tools {sets: [...]}` adds it (its schemas and `lighting`'s together pass what a client holds) |
| `setlist`, `transport`, `session` | the rest of each | no |

Never offered: the window's, the mixer's, editing's, MIDI's, comping's and
the chart's sets. `run` still reaches any action by name, and `actions`
searches them all.

**`studio_use_song {song: "<title>"}`** points every later call at that song,
open or not; the open song, the transport and an outside player followed are
left alone. `{song: null}` points back at the open one. The effect library is
the app's, so `effect_library_*` calls go to the app whichever song is
pointed at (the client sends them without the song, and the engine's
`run_on` answers them from the app too).

## The workflow

1. **Read the set.** `lighting_setlist`: each song's title, its show
   (`sidecar` with its name and whether `Ignition/<name>.ignition` is here,
   `in_the_session`, or `dark`), its lighting items and clips, sections,
   length.
2. **Read the song.** `studio_use_song`, then `lighting_song` (sections in
   bars, beats and seconds; the tempo map), `lighting_show_of_song` (what
   each lane plays per section; tracks named `Hits…` are counted, `hits:
   true` lists them), `lighting_shows` (every item, lane and clip with its
   id), `lighting_rig` (groups, focus points), `lighting_palettes` (colours,
   positions, beams, effects, schemes; `{group: "<name>"}` lists that
   group's desk columns and their entries).
3. **Program it.** `lighting_change {at: {section, nth}, track, colour,
   level, position, effects}` changes what plays on the clips already there
   (answers each clip with what it was). `lighting_place {item, lane, at,
   look | effect | press}` adds a clip; a lane holds one clip at a time, so
   an effect or look over one that's there goes on a lane of its own
   (`lighting_add_lane`), at `priority` 3 or 4 to win. `placements` puts
   many as one undo step.
4. **Check it with no rig.** `lighting_check {from, to}` after every change
   (dark spans, flashing, unlit sections, `colours` pressed against what
   renders, movers' aims); `lighting_picture {bar, beat}` is the stage from
   above as a picture, with each fixture's colour and level.
5. **Save.** `project_file_save_session` writes the song: a sidecar show's
   changes go to `Ignition/<show>.ignition`, the session text stays as it
   was. `history_undo` takes a step back.

## The jobs (each a prompt)

| Prompt | The calls, in order |
|---|---|
| `program-a-song {song, brief}` | `studio_use_song` → `lighting_song`, `lighting_show_of_song`, `lighting_rig`, `lighting_palettes` → (no item: `lighting_start_show`) → `lighting_place {placements}` / `lighting_change` → `lighting_check`, `lighting_picture` → `project_file_save_session` |
| `make-an-effect {idea, song}` | `effect_library_list_effect_files`, `effect_library_read_effect_file` (the format) → `effect_library_create_effect_file {name, source}` (refused with its line if it doesn't load) → `lighting_place {effect: {effect, bars}}` on a lane of its own → `lighting_picture` at two beats to see it move |
| `make-a-look {look, song}` | `lighting_palettes` → `palette_add_palette` (a colour) or `lighting_set_scheme` (role slots; it becomes the song's scheme) → `lighting_change {colour, level, position}` or `lighting_place {look}` → `lighting_check` (`as_pressed`), `lighting_picture` → save |
| `make-a-busk-look {look, song}` | `studio_use_song` → `lighting_busk_looks` (energy levels, the looks in the Console's order), `lighting_palettes {group}` (a group's columns and entries by name; no desk: `lighting_desk_from_rig`) → `lighting_busk_look {look, steps, cells: [{step, focus, columns: [{column, entries, level}]}]}` → `index` / `rename` to arrange → `lighting_busk_looks` → `project_file_save_session` |
| `update-a-song {song, change}` | `lighting_setlist` → `studio_use_song` → `lighting_show_of_song` → `lighting_change {at: {section, nth}, track, …}` → `lighting_check` → `project_file_save_session` |

Effects are Luau ([concepts](concepts.md#effects)): `kind`, `weight`, `tags`,
`about`, and a `frame` function of the clock (`ctx.bar_phase`…) and the
fixture's places (`f.side`, `f.height`, `f.rank`), never group names or
metres. An agent's new effect is saved in the user folder (`<data
dir>/studio/lighting/effects`); one every show could use belongs in the
factory library ([README](README.md#promoting-an-item)).

## Proved on the recital (2026-12-11)

On a copy of the recital (the vault's sessions and sidecars, 18 songs) under
`target/`, over stdio:

- `lighting_setlist`: 18 songs, every one lit by its `Recital 2026` sidecar.
- For You: `lighting_add_lane` ×2, `lighting_place` a Deep Blue look over the
  Bridge and `comet` over Verse 2, `lighting_check` (`as_pressed: 1.0`),
  `lighting_picture`.
- `effect_library_create_effect_file` `side ripple` (a crest across the
  stage), placed on For You and seen moving between two pictures.
- `palette_add_palette` `Recital Teal`, `lighting_change` over For You's
  Verse 1: renders as pressed.
- Fire (pre-programmed): `lighting_change` Chorus 2's wall bars to Deep
  Blue, `project_file_save_session` (the sidecar changed, the session text
  didn't); a fresh Ignition reads every change back.

- Fire's Chorus 2 (100-116 s, bars 51-58) renders white about 3% of the
  time (`as_pressed` 0.966 on Wall Bars, RockStrips, Tree Faces, Movers):
  that is the white hit on bar 54 (106.0-106.5 s: the `White Full`
  presses, clips 195 and 178, and the Open White priority-4 hits 272 and
  273), 0.5 s of 16. `lighting_check {from: 106, to: 108}` has all the
  white; 100-106 and 108-116 have none. Not a bug.
- Busk looks (2026-12-11, later): on Fire, `lighting_busk_look` made
  `Fire Wall` (steps Embers 0.2 and Blaze 1.0; Embers at all, Blaze at all
  and at silhouette, Wall Bars and RockStrips columns by name, `fire`
  hits) and `Fire Hush`; a cell naming `Chartreuse` was refused with the
  column's entries; `Fire Hush` renamed and moved first, `history_undo`
  took both back, moved first again, saved: the sidecar changed, the
  session text didn't, and a fresh server's `lighting_busk_looks` lists
  `Fire Hush`, `Fire Wall` with every cell.

`apps/ignition/tests/integration/mcp.rs` keeps this green on a one-song library made
from show-import's Out Of The Black fixture.

## Busk looks (the Console's)

The Console's Looks page lists the open song's desk looks, in order, then
the library's looks not on the desk (a library look lands on the desk when
it's played). A desk look is a grid: its energy steps × the five focus
steps (dark, silhouette, ambient, lead, all), each cell what the desk's
columns select ([concepts](concepts.md#looks)). An agent works them by name:

- `lighting_busk_looks`: the desk's energy levels; each look's id, name,
  place, steps (id, name, `at` on the fader), FX changes and recorded cells
  (step, focus, columns and entries by name, level).
- `lighting_busk_look {look, …}`: makes the look when the desk has none of
  that name, then `rename`, `steps` ([{name, at}]; a step keeping its name
  keeps its cells), `cells` (each recorded over what was there), `clear`,
  `fx` ({kind, include, exclude}), `index` (moved there: the Console's
  order), or `remove: true`. Columns by name or id, or `group` + `family`;
  entries by name. It is the desk's own look actions (`desk.add_look`,
  `desk.record_look_cell`, …), each checked by the desk's rule before any
  is sent: refused whole, naming what the desk has. One undo step.

A song with no desk (lighting from a show's clips alone) gets one from
`lighting_desk_from_rig` first. The recital's songs each have one (Fire:
110 columns) and no desk looks yet. Busk looks are the song's: they're
saved with its show and show on the Console when that song is open.

## Known gaps
- **Library looks and colour presets** (`ignition-library` JSON) and a song's
  Ignition plan and cues (`desk_set_ignition_plan`, `desk_set_ignition_cues`)
  are reachable through `run`; the lens doesn't check a plan yet.
- `--offline` serves one session on an engine of its own, without
  `studio_use_song` or `lighting_setlist`'s songs (no setlist); use
  `--library`.
