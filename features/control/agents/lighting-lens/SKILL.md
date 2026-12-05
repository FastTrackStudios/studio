---
name: light-a-song
description: Program a light show for the open song through Studio's MCP and check it with no rig in sight. Use when asked to light a song, add looks to sections, add hits on markers, or check a show.
---

# Light a song

You have Studio's MCP: `studio mcp`, with the tool set `lighting` (call `tools {"sets": ["core", "lighting"]}` if `lighting_*` tools aren't listed). Everything here is a tool call: no files, no rig, no eyes. Each write is one undo step; a refusal says what to read before trying again.

## 1. Read (four calls)

| call | what you learn |
|---|---|
| `lighting_song` | the sections with start/end in seconds, **bar** (from 1) and **beats** (quarter notes from the song's start), the markers, tempo and meter, the length |
| `lighting_rig` | the fixtures (chan, name, type, `mover`, where they hang, their groups), the groups and how many fixtures each has, the focus points |
| `lighting_palettes` | the colour, position, beam, intensity and fx palettes by name; the schemes (`Primary`, `Accent`… slots); the scheme in use |
| `lighting_shows` | what's already programmed: lighting items, lanes, clips (with the section each starts in) |

Don't read `read_get_project` unless something here is missing: it is the whole project.

## 2. Plan before you write

Write down, per section, one line: which group, which colour, which level, moving or not. Rules that make a show read well:

- **One look per section per group.** A verse is calmer than its chorus: lower level (0.5 to 0.7), fewer groups lit, slower or no movement. A chorus is fuller: level 1, every group, the accent colour.
- **Colour by scheme slot, not by name**, when a scheme is in use: `Primary` for the song's main colour, `Accent` for the lift. Changing the scheme later recolours the whole show.
- **Nothing dark by accident.** Every section has something lit unless the song asks for a blackout (an intro on a single spot, a dead stop): say so in your plan.
- **Hits on markers** (`Hit`, `Drop`, a downbeat): a short clip, one bar or less, priority 4, on top of the section's look. A hit holds colour and level, never a position (movers stay where they are).
- **Movers** (`mover: true`) take a position (a focus point) and may take a beam; give them their own lane.
- **No strobing faster than 3 times a second.** The check reports it, and the venue's safety rules clamp it anyway.

## 3. Write

1. `lighting_start_show` once, with a lane per group you'll use:
   ```json
   {"lanes": [{"name": "Pars", "target": {"group": "Pars"}}, {"name": "Movers", "target": {"group": "Heads"}}]}
   ```
   It answers the `item` and each lane's id. A song already lit (`lighting_shows` lists an item) needs no new item: place on its lanes.
2. `lighting_place` once per section per lane:
   ```json
   {"item": 12, "lane": 1, "at": {"section": "Chorus", "nth": 2}, "look": {"colour": "Primary", "level": 1.0}, "fade_in": 1}
   ```
   - `at`: a section (`nth` for its 2nd time), `{"bars": [17, 24]}` (first and last bar), or `{"seconds": [a, b]}`.
   - The content is a `look` (palettes by name: `colour`, `position`, `beam`, `level`), an `effect` (`{"effect": "Pulse", "bars": 1}`), or any `content` that `lighting_item_edit_lighting` takes.
   - Optional: `fade_in`/`fade_out` in beats, `intensity`, `priority` (2 a look, 3 pinned over looks, 4 a hit), and a `target` of its own.
   - Hits: `{"at": {"bars": [13, 13]}, "look": {"colour": "<a bright colour palette from lighting_palettes>", "level": 1.0}, "priority": 4}`.
3. Many writes as **one undo step**: `batch` with `{"calls": [{"name": "lighting.place", "args": {…}}, …], "label": "Light the chorus"}`. If one is refused, none is kept, and the answer names the step.
4. Missing a colour? `palette_add_palette {"palette": {"name": "Teal", "body": {"kind": "colour", "red": 0.0, "green": 0.6, "blue": 0.6}}}`. A scheme: `palette_add_scheme` then `palette_set_scheme`.

## 4. Check (no rig needed)

`lighting_check` evaluates the whole song offline, as the engine plays it with safety applied, and answers:

- **`sections`**: each section, per group, with:
  - `level` (its mean, 0 to 1) and `peak`;
  - `lit` (the share of the time it is lit);
  - `colours` (most shown first, e.g. `"red #ff0000"`);
  - `moves` (whether movers moved);
  - `strobe`.
- **`findings`**: each with words you can act on (`says`):

  | finding | what it means |
  |---|---|
  | `dark` | everything is dark for two seconds or more |
  | `nothing_programmed` | a section with no clip in it |
  | `never_lit` | a group never lit |
  | `flashing` | a group flashing faster than 3 times a second |

- **`ok`**: true when nothing was found.

Compare each section's line in your plan with what the check says. Look at one moment with `lighting_picture {"bar": 33}`: the stage from above as a picture, plus each fixture's colour and level.

For the 3D stage: `lighting_frame {"bar": 33}` answers that moment's DMX bytes. Saved as a file, `stage-viz --venue <venue folder> --frame frame.json --snapshot chorus.png` renders the venue lit by exactly that, with no network and no engine playing.

## 5. Fix, and check again

- A finding you meant (a blackout intro): leave it, and say so when you report.
- A finding you didn't mean: place what's missing, or move or remove the clip:
  - move it: `lighting_item_edit_lighting {"id": item, "edit": {"edit": "move_clip", …}}`;
  - remove it: `{"edit": "delete_clip", "clip": n}`.
- Wrong look: undo it (`history_undo`), or place again over it (the later clip on the same lane wins where they overlap only if it has a higher priority; better to delete and place).
- Check again until every section matches your plan.

## 6. Report

Say, per section: what's lit, in what colour, at what level, moving or not; which hits are where; every finding left and why. Attach one `lighting_picture` of the chorus.

## Programming with the desk (#1149 steps 4 and 5)

When the show has a desk (`lighting_palettes` lists `desk` columns), program it as **presses**, not as looks with their own palettes. A press selects one entry of one column for a span, exactly as a hand would, so the show and the person at the desk play the same thing.

1. Read the desk: `lighting_palettes` answers each column (`column` id, `name`, `target`, `family`, `tier`), its `entries` (`entry` id, `name`, `plays`, `mode`) and what's `live` on it now.
2. Missing a column? Add one: `desk_add_column {"index": 9, "column": {"id": 3, "name": "Pars colour", "target": {"group": "Pars"}, "family": "colour", "tier": "look", "exclusive": "one", "entries": [{"id": 1, "name": "Red", "mode": "latch", "content": {"content": "palette", "palette": {"kind": "colour", "name": "Red"}}}]}}`. Add an entry: `desk_add_desk_entry {"column": 3, "index": 9, "entry": {…}}`. A column sets one family only: a colour column colours, and an intensity column (an `intensity` palette like `{"kind": "intensity", "level": 1.0}`) lights. Most looks need both.
3. `lighting_start_show` with a lane per column: `{"lanes": [{"name": "Pars colour", "column": 3}, {"name": "Pars level", "column": 4}]}`. The lane takes its column's target.
4. `lighting_place` with `press`, once per section per column:
   ```json
   {"item": 12, "lane": 1, "at": {"section": "Chorus", "nth": 2}, "press": {"column": 3, "entry": "Red"}, "fade_in": 1}
   ```
   - `intensity` is the press's level, and `fade_in`/`fade_out` are in beats. No `target` or `priority`: those come from the column and its tier.
   - A lane that plays no column takes the press's column. A lane playing another column refuses the press.
   - An entry the column doesn't have is refused, and the refusal names the entries it does have.
5. Check as before. `lighting_item_read_unreachable {"item": 12}` lists the clips no press could play (looks, effects, cues): in a show programmed on the desk, it's empty.

While the show plays, a person's select on a column holds it until that column's next clip on the timeline, or for 16 bars when no clip follows. A locked column (`playback_lock_column`) holds until it's released. You don't program this; it's why each section's press matters: it gives the column back to the show.
