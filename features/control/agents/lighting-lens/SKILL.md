---
name: light-a-song
description: Program a light show for the open song, or every song of a set, through Studio's MCP and check it with no rig in sight. Use when asked to light a song or a set, give a song a venue's rig and desk, add looks to sections, add hits on drum onsets or markers, or check a show.
---

# Light a song

You have Studio's MCP: `studio mcp`. Everything here is a tool call: no files, no rig, no eyes. Each write is one undo step; a refusal says what's wrong and what to read before trying again.

**Tools.** The `lighting` set holds what programming a song needs; fixture types, safety rules, DMX outputs and the cue list by hand are `lighting_rig` (big schemas, ask for it only when you edit those). Start the server with the lighting set: the client's config `{"command": "studio", "args": ["mcp", "--tools", "core,lighting"]}`. A set chosen with `tools {"sets": ["core", "lighting"]}` lasts only for that connection, so on a new connection choose it again (or use the config's `--tools`). Any action is reachable through `run {"name": …}` whatever the sets.

## A fresh song, in order

A song with no rig yet (`lighting_rig` lists no fixtures) is lit in this order; each step is below.

1. **The venue**: `lighting_import_venue {"venue": "<the venue folder's path>"}`. The folder (`fixtures.json`, `groups.json`, `palettes.json`…) becomes the song's rig: fixtures, groups, focus points, and the venue's colours as palettes. It answers what came in and what didn't (a fixture type Studio doesn't know). One undo step.
2. **The scheme**, before the desk: a venue brings colours but no scheme, and the desk's colour and hit columns take the scheme's slots (`Primary`, `Accent`…) only if one is in use when it's made. A desk is made once (a second `lighting_desk_from_rig` is refused), so choose the song's colours now: `lighting_set_scheme {"name": "Song", "slots": {"Primary": "Blue", "Accent": "Amber"}}` makes it and puts it in use (the slots name colour palettes from `lighting_palettes`). The same call with a scheme's name gives it new slots: redefine a scheme rather than making a second and leaving the first unused. With no scheme in use, `lighting_desk_from_rig` refuses and says how. Changed the scheme after the desk (or added palettes)? `lighting_desk_refresh {}` adds what's new (the slots, their `<slot> Full` hits) and changes nothing that's there, hand-made entries included.
3. **The desk**: `lighting_desk_from_rig {}`. A starting desk: for each group a level column (`Low` 0.3, `Half` 0.5, `Soft` 0.6, `High` 0.8, `Full`, `OFF`), a colour column (the scheme's slots first, `Primary`, `Accent`…, then the colour palettes), position (movers only), beam, FX, and a hits column (`Full`, then each slot and colour at full, `Blue Full`, then the one-shot effects). It answers how many columns and entries and one line per group: its columns' ids by family (`{"group": "Wall Bars", "columns": {"intensity": 41, "colour": 42, "hit": 45}}`); `lighting_palettes {"group": "Wall Bars"}` gives that group's entries. A show programmed with looks before there was a desk: `lighting_convert_show {}` makes it presses instead.
4. **Read** (step 1 below): `lighting_song`, `lighting_rig`, `lighting_palettes`, `lighting_brief`, `lighting_hits`.
5. **Start the show** with a lane per column you'll press (`{"name": "Pars colour", "column": 3}`): see "Programming with the desk".
6. **Place the presses**: per section, a level and a colour for each group you light, a position for the movers. All of them in **one** `lighting_place` with `placements`.
7. **Place the hits** on `lighting_hits`' `picks`, on the hit columns' lanes, in one more `placements` call (see "Hits on the drums").
8. **Check** (`lighting_check`), fix, then **review** (`lighting_review`) until it's `ok`.
9. **Report**, then **save** (always last).

## On a real rig

A venue's rig is dozens of groups and a desk of a hundred columns. Before placing the whole song:

- **Read narrowly.** `lighting_palettes` is compact (each column's entries by name); narrow it to what you're programming: `{"group": "Wall Bars"}`, `{"family": "colour"}`, `{"columns_only": true}`. Ask for `{"full": true}` only for one group when you need what an entry plays.
- **Choose groups that don't overlap.** `lighting_rig`'s groups each list their `overlaps`: `inside` another group, `contains` one, `same`, or `shares` some fixtures. Two lanes on overlapping groups fight over the shared fixtures (the higher priority wins, then the later clip), so a look you pressed on one may never show. Pick a set with no overlaps between them (e.g. the lamps of each tower, the wall bars, the floor strips, the movers), and use a bigger group only when a whole section is one look.
- **Master and cells.** A fixture patched lamp by lamp has one record per lamp (`cell` 1, 2, …, each with a `master`) and a master record (cell 0) holding the fixture's own level, strobe and bar-wide colour. `lighting_rig` says it: the lamps' group `needs_master` (Room 138's `Tower Lamps` needs `Towers`), the masters' group has `lamps_in`. The masters' level column covers the masters and their lamps both: `Towers level` `Full` opens every tower lamp, so press it once and colour the lamps' group (`Tower Lamps colour`); the lamps' own level column dims them one by one. Don't colour the masters' group as well (its bar-wide colour is the whole fixture's and can cover the lamps'). With no level pressed on either, the lamps stay dark.
- **A look needs a colour and a level.** A colour column only colours: with no level press on that group the fixtures stay dark. How bright is the level press's entry (`Low` to `Full`); `intensity` on a level press scales it, and on a colour press does nothing, so it's refused. A hit is one press: a hits column's `Blue Full` holds the colour and the level together and lights even a dark group.
- **Wheels.** A fixture with no colour mixing shows the nearest slot of its wheel; `not_as_pressed` lists the slots it has. `lighting_rig` marks a fixture `wheel_guessed` when its wheel's order isn't verified: its colours may come out as a neighbouring slot, so look at it with `lighting_picture` before trusting them.
- **Movement effects.** A movement effect on movers (a circle, a sway) moves each head around where its pressed position aims it, so press the position and ride the effect on it. The check compares each head's mean aim with the position (`not_aimed_as_pressed` when it's elsewhere).
- **Verify one fixture per group first.** Place one section, then `lighting_picture` at a bar in it and read one fixture of each group: its colour (`#rrggbb`) and level. If a group shows the wrong colour or none, fix the group or the column before placing the rest. `lighting_check`'s `colours` and its `not_as_pressed` findings say the same for every group and section once the song is placed.
- **One call per kind of thing.** Every section's presses in one `lighting_place` with `placements`; the hits in one more. `batch` takes several different tools in one undo step, by op or tool name:
  ```json
  {"label": "Hit entries", "calls": [
    {"name": "desk.add_desk_entry", "args": {"column": 40, "index": 9, "entry": {"id": 20, "name": "White", "mode": "latch", "content": {"content": "palette", "palette": {"kind": "colour", "name": "White"}}}}},
    {"name": "desk_add_desk_entry", "args": {"column": 41, "index": 9, "entry": {"id": 20, "name": "White", "mode": "latch", "content": {"content": "palette", "palette": {"kind": "colour", "name": "White"}}}}}
  ]}
  ```
- **Time outside the sections counts.** A count-in before the first section and a tail after the last are spans of their own in the check and the review (`(before the first section)`, `(after the last section)`). Light them, or declare them dark: `{"declared": {"dark": ["before", "after"]}}`.

## 1. Read (five calls)

| call | what you learn |
|---|---|
| `lighting_song` | the sections with start/end in seconds, **bar** (from 1) and **beats** (quarter notes from the song's start), the markers, tempo and meter, the length |
| `lighting_rig` | the fixtures (chan, name, type, `mover`, where they hang, their groups), the groups and how many fixtures each has, the focus points |
| `lighting_palettes` | the colour, position, beam, intensity and fx palettes by name; the schemes (`Primary`, `Accent`… slots); the scheme in use; **`names`: every name a look or an effect may use** (`colours`, `positions`, `beams`, `effects` with which are one-shot hits); the desk |
| `lighting_shows` | what's already programmed: lighting items, lanes, clips (with the section each starts in) |
| `lighting_hits` | where the drums hit, and the session's Hits track (each MIDI note a hit, `kind: track`): per section each onset (`kick`, `snare`, `crash`…) with its strength, seconds, bar and beat; the counts; the band's other markers apart (`notes`); and **`picks`**, the onsets a light hit suits (see "Hits on the drums") |
| `lighting_brief` | the song beyond its form, including **`chart`**: per chart section its dynamics (`mp`, `mf`, `f`, crescendo), a key or tempo change, its accented hits and stops, its cues. Light by these: a section marked `f` is fuller than one marked `mp`; accents and stops are hits, and `chart.events` gives each one (and every cue, dynamic and key change) its seconds, bar and beat, ready for `at`; a key change is a place to change colour. Every `bar` in the lighting reads is the project's, the one `at.bars` takes; a chart's own number is `chart_bar` (1 after the count-in). Also: tempo and meter changes, the key, the markers with bars, and per section which tracks play and which enter or leave (the arrangement's density: where the energy is). Loudness isn't measured; it says so |

Don't read `read_get_project` unless something here is missing: it is the whole project.

## 2. Plan before you write

Write down, per section, one line: which group, which colour, which level, moving or not. Rules that make a show read well:

- **One look per section per group.** A verse is calmer than its chorus: lower level (0.5 to 0.7), fewer groups lit, slower or no movement. A chorus is fuller: level 1, every group, the accent colour.
- **Colour by scheme slot, not by name**, when a scheme is in use: `Primary` for the song's main colour, `Accent` for the lift. Changing the scheme later recolours the whole show.
- **Nothing dark by accident.** Every section has something lit unless the song asks for a blackout (an intro on a single spot, a dead stop): say so in your plan.
- **Hits on markers** (`Hit`, `Drop`, a downbeat): a short clip, one bar or less, priority 4, on top of the section's look. A hit holds colour and level, never a position (movers stay where they are).
- **Hits on the drums**, when `lighting_hits` finds onsets: hit the big ones, not every one. A hit per kick is hundreds of clips and reads as flicker. Use `picks`: the crashes and cymbals, the snares at 80% or more and the band's hit markers, at most one a beat and two a bar. A verse with soft snares has no picks: leave it unhit.
- **Movers** (`mover: true`) take a position and may take a beam; give them their own lane. A position is a focus point by name (`lighting_rig`'s `focus_points`, e.g. `"Centre"`) or a position palette (a focus point, a direction or pan/tilt).
- **One lane holds one clip at a time.** An effect over a look, or a hit over a section, goes on a lane of its own (give `lighting_start_show` more lanes, or `lighting_add_lane {"item": 12, "name": "Hits", "target": {"group": "Pars"}}` (or `"column": 7`), which answers the new lane's id). A clip overlapping another on its lane is refused, saying so.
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
   - `at`: a section (`nth` for its 2nd time), `{"bars": [17, 24]}` (first and last bar, whole bars), `{"bar": 33, "beat": 2.5, "beats": 0.5}` (from a beat for so many beats: a hit), or `{"seconds": [a, b]}`.
   - The content is a `look` (palettes by name: `colour`, `position`, `beam`, `level`, and `effects` riding on it), an `effect` (`{"effect": "chase", "bars": 1}`), or any `content` that `lighting_item_edit_lighting` takes. Every name must be in `lighting_palettes`' `names`; anything else is refused, listing what there is.
   - Optional: `fade_in`/`fade_out` in beats, `intensity`, `priority` (2 a look, 3 pinned over looks, 4 a hit), and a `target` of its own.
   - Hits: `{"at": {"bar": 13, "beat": 1, "beats": 0.5}, "look": {"colour": "<a bright colour palette from lighting_palettes>", "level": 1.0}, "priority": 4}`.
3. Hits on the drums, cheaply: take `lighting_hits`' `picks` and place them all in **one** call, each a beat or less (`{"seconds": [s, s + 0.25]}` at 120 bpm), on a hit lane:
   ```json
   {"item": 12, "placements": [{"lane": 5, "at": {"seconds": [24.0, 24.25]}, "press": {"column": 7, "entry": "Accent Full"}}, {"lane": 5, "at": {"seconds": [24.5, 24.75]}, "press": {"column": 7, "entry": "Accent Full"}}]}
   ```
   Without a desk, the same with `"look": {"colour": "White", "level": 1.0}, "priority": 4` in place of `press`. One call for the whole song's hits; never one call per hit.
4. A whole show as **one undo step**: give `lighting_place` a list, `{"item": 12, "placements": [{"lane": 1, "at": {"section": "Intro"}, "look": {…}}, {"lane": 2, …}, …]}`. If one is refused, none is kept, and the answer names the placement (`placement 3: …`). `batch` is one undo step too, in a window as headless; `placements` is fewer calls.
5. Missing a colour? `palette_add_palette {"palette": {"name": "Teal", "body": {"kind": "colour", "red": 0.0, "green": 0.6, "blue": 0.6}}}`. A scheme: `palette_add_scheme` then `palette_set_scheme`.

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
  | `dips_dark` | everything dips to black for more than a beat inside a section that's lit around it (a level fading up from zero, a gap between two clips on a level lane) |
  | `nothing_programmed` | a section with no clip in it |
  | `never_lit` | a group never lit |
  | `flashing` | a group flashing faster than 3 times a second |

- **`ok`**: true when nothing was found.

Compare each section's line in your plan with what the check says. Look at one moment with `lighting_picture {"bar": 33}`: the stage from above as a picture, plus each fixture's colour and level.

For the 3D stage: `lighting_frame {"bar": 33}` answers that moment's DMX bytes. Saved as a file, `visualizer-3d --venue <venue folder> --frame frame.json --snapshot chorus.png` renders the venue lit by exactly that, with no network and no engine playing.

Findings also include `never_aimed`: movers lit but still at their rest position (give their lane a look with a position).

## 5. Fix, and check again

- A finding you meant (a blackout intro): leave it, and say so when you report.
- A finding you didn't mean: place what's missing, or move or remove the clip:
  - move it: `lighting_item_edit_lighting {"id": item, "edit": {"edit": "move_clip", …}}`;
  - remove it: `{"edit": "delete_clip", "clip": n}`.
  - remove many at once (a lane, a section, or the whole item), one call and one undo step: `lighting_clear {"item": 12, "lane": 3, "section": "Verse", "nth": 2}`. Don't `batch` deletes one by one.
- Wrong look: undo it (`history_undo`), or place again over it (the later clip on the same lane wins where they overlap only if it has a higher priority; better to delete and place).
- Check again until every section matches your plan.

Before reporting, judge the show: `lighting_review` scores it by this recipe's rules:
- every section lit;
- verses calmer than choruses (big: a chorus, refrain, hook or drop; a pre-chorus, a down chorus and a breakdown aren't big);
- a hit at every hit marker;
- movers used and aimed, and pointing where the position pressed aims them (`not_aimed_as_pressed`: a movement effect or another lane's position has replaced the aim);
- colours through the scheme;
- no section the same as the one before;
- each group's colour rendering as pressed (`colours_as_pressed`: a press of Blue that renders green is a finding, naming the group and section);
- when the song has drum onsets, hits that follow the drums: each lands on an onset or a marker, a section with cymbals gets one, and no section takes more than two a bar.

Each rule passes or comes with findings in words; a rule that doesn't apply (no verse and no chorus to compare: a pre-chorus is neither) says why in `says`. A score that passes with rules not applying isn't a show checked: look at the picture. A dark section you meant (a count-in, a tail, an intro on nothing): **declare it with the show**, `lighting_declare {"section": "(before the first section)", "reason": "count-in, dark on purpose"}`. It's saved with the session, so every later check, on the song reopened too, lists it under `declared` with your reason instead of as a finding. If the span grows or something programmed over it changes, it's reported again (`stale_declaration`); declare it again or let it go (`lighting_undeclare {"id": n}`). `lighting_declarations` lists them and whether each holds. For one check only, `{"declared": {"dark": ["Intro"], "same": ["Chorus"]}}` (the review and the check take it); a repeat you meant goes in `same`. No bar takes more than two hits; a band figure you light stab for stab goes in `{"declared": {"busy_bars": [85]}}`. Fix until `ok`, or say in the report why a rule is left.

## 6. Report

Say, per section: what's lit, in what colour, at what level, moving or not; which hits are where; every finding left and why. Attach one `lighting_picture` of the chorus.

## 7. Save (always last)

The show is in the session's history as soon as it's placed; saving writes the session's text to disk, so it's there after Studio closes. Do it last, after the check is clean and you've reported:

- `project_file_save_session {}` — the session's folder.
- A song opened from a file with no session folder (a project description, a REAPER project): `project_file_save_session {"to": "<folder>/<Song name>"}`; it answers the file it wrote.

A save refused says why (`untitled`: give `to`). Don't skip this step: an unsaved show is lost when Studio closes.

## Programming with the desk (#1149 steps 4 and 5)

When the show has a desk (`lighting_palettes` lists `desk` columns), program it as **presses**, not as looks with their own palettes. A press selects one entry of one column for a span, exactly as a hand would, so the show and the person at the desk play the same thing.

1. Read the desk: `lighting_palettes` answers each column (`column` id, `name`, `target`, `family`, `tier`), its `entries` (`entry` id, `name`, `plays`, `mode`) and what's `live` on it now.
2. Missing a column? Add one: `desk_add_column {"index": 9, "column": {"id": 3, "name": "Pars colour", "target": {"group": "Pars"}, "family": "colour", "tier": "look", "exclusive": "one", "entries": [{"id": 1, "name": "Red", "mode": "latch", "content": {"content": "palette", "palette": {"kind": "colour", "name": "Red"}}}]}}`. Add an entry: `desk_add_desk_entry {"column": 3, "index": 9, "entry": {…}}`. A column sets one family only: a colour column colours, and an intensity column (an `intensity` palette like `{"kind": "intensity", "level": 1.0}`) lights. Most looks need both.
3. `lighting_start_show` with a lane per column: `{"lanes": [{"name": "Pars colour", "column": 3}, {"name": "Pars level", "column": 4}]}`. The lane takes its column's target.
4. `lighting_place` with `press`, once per section per column:
   ```json
   {"item": 12, "lane": 1, "at": {"section": "Chorus", "nth": 2}, "press": {"column": 3, "entry": "Red"}, "fade_in": 1}
   ```
   - `intensity` scales a level press's level (Full at 0.5 is Half); a colour, position or beam press takes none (refused: it would do nothing). `fade_in`/`fade_out` are in beats. No `target` or `priority`: those come from the column and its tier.
   - A lane that plays no column takes the press's column. A lane playing another column refuses the press.
   - An entry the column doesn't have is refused, and the refusal names the entries it does have.
5. Check as before. `lighting_item_read_unreachable {"item": 12}` lists the clips no press could play (looks, effects, cues): in a show programmed on the desk, it's empty.
6. Hits on the desk: a column of their own, `{"family": "hit", "tier": "hit", "exclusive": "any"}` (hits stack, and a hit overrides the looks), on the group it flashes; its entries hold colour and level together (`Blue Full`), or a one-shot effect, never a position, so movers stay put. A hit is one press, for a bar or less at the marker, on its own lane: `{"lane": 5, "at": {"bar": 13, "beat": 1, "beats": 0.5}, "press": {"column": 7, "entry": "Blue Full"}}` (`{"bars": [13, 13]}` would be the whole bar). A press on the timeline plays its entry for the clip's span whatever the entry's mode: `lighting_desk_from_rig`'s hit columns (`<group> hits`, flash entries for a hand: `Full`, each slot and colour at full, each one-shot effect) take timeline presses as they are.

While the show plays, a person's select on a column holds it until that column's next clip on the timeline, or for 16 bars when no clip follows. A locked column (`playback_lock_column`) holds until it's released. You don't program this; it's why each section's press matters: it gives the column back to the show.

## Busk looks for the Console

The Console's Looks page plays the desk's looks: each a grid of energy steps × focus (dark, silhouette, ambient, lead, all), each cell what the desk's columns select. `lighting_busk_looks` reads them (in the Console's order, cells by name); `lighting_busk_look {look, steps, cells: [{step, focus, columns: [{column, entries, level}]}], rename, index, clear, fx, remove}` makes and changes one by name, one undo step. Record the calmest and peak steps at `all` at least; no front light at silhouette or dark. docs/ignition/mcp.md, "Busk looks".

## Lighting a whole set

A set shares one rig, one set of palettes and one desk; each song keeps its own show. Each song stays its own session: it opens, plays, checks and saves alone, with its own undo. The rig is **copied** from one song to the rest of its set, not referred to, so an edit to the rig, a palette or the desk in one song reaches the others only when the copy runs again.

Tools: `--tools core,lighting,setlist` (the setlist set opens songs: `perform_*`, `read_get_setlists`).

1. Open the set at its first song: `read_get_setlists {}`, then `perform_open_setlist {"setlist": "<id>"}`.
2. Give that song the rig and the desk: `lighting_import_venue`, `lighting_desk_from_rig`, and any palette or desk entry you'll want in every song (a colour, a scheme). Save it (`project_file_save_session {}`).
3. Copy it to the set: `setlist_lighting_copy_to_set {"setlist": "<id>"}`. Every other song of the set whose session is here gets the rig, the safety rules, the palettes and the desk, written into its session; its own lighting items, cue lists and library are kept. It answers, per song, `changed`, `same`, or why not (a song never saved has no session to write into: open it, save it, and copy again).
4. Light each song in turn: `perform_go_to_song {"entry": <entry id>}` (or `perform_next_song`), then steps 1 to 7 of this recipe, skipping the venue and the desk (they're there). Save before moving to the next song.
5. Changed a palette or the desk while lighting a song? Save, and run `setlist_lighting_copy_to_set` again from that song, so the rest of the set has it. A song already the same answers `same`.

Report per song, as in step 6, and say which songs the copy couldn't reach.
