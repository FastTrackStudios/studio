# The project document, and the session folder

| Crate | Kind | What it does |
|---|---|---|
| `project` | contract | the project's values, every action, the rule for each, the `Project` service |
| `project-conformance` | conformance | what every holder of the project promises |
| `loro-project` | library | the project as a Loro document: its layout, an action stored as the difference it makes, undo per copy |
| `project-document` | impl | that document in memory, its changes as bytes to send to other copies |
| `session-text` | library | the project as text, `<name>.session`: written, read back, imported as the actions that make the difference |
| `session-history` | impl | the session folder: the document kept in `.session-history`, the text written on save |

## A session is a folder

```text
Song/
  .session-history   the source of truth: every step, as it happens (Turso, one local file)
  Song.session       the project as text, written from the history on save
  Media/kick.wav …   the media, beside them; an item's `source` is relative to the folder
```

`.session-history` is a SQLite-format file written by embedded Turso. Nothing
in it goes anywhere else: there's no sync and no network. It holds the Loro
document as an append-only table of updates (one per step, undo included),
a snapshot every 64 updates and on each save, and a save point for every
`.session` written: which update it was written at, and the SHA-256 of its text.

Opening a folder:

| The folder has | It opens as |
|---|---|
| a history, and a `.session` whose hash is the last save's | the history |
| a history, and a `.session` changed since (by hand, by a script) | the history, then the text imported on top: one undo step |
| a `.session` and no history | a history built from the text (one step) |
| neither | a new, empty session |

```sh
engine new Song                 # a new session folder, opened
engine open Song                # by the rules above
engine save                     # writes Song/Song.session
engine import other.session     # its differences from the project now, as one undo step
engine open song.rpp            # a REAPER project, imported into the open session as one step
```

The same over HTTP (`POST /new`, `/open`, `/save`, `/import`, each `{"path": …}`) and MCP (tools `new`, `open`, `save`, `import`).

## The format

[Styx](https://styx.bearcove.eu). One section per part of the project, one
line per thing in it, every thing with an id written with it, every list in
the order the project keeps it. A field at its default is left out (a gain
of 0 dB, a pan of 0, `false`, nothing). The same project is always the same
bytes.

```styx
// A Studio session. Edit it and import it: what changed is applied as one undo step.
version 1
tempo {bpm 96.5, signature 4/4}
tempo-changes (
    {at 8, bpm 120, signature 6/8, shape linear, tension 0.25}
)
timebase time
recording {mode punch, start 4, end 8.5, pre-roll 2, count-in true}
master {mute true}
mixing {pan-mode stereo-pan, pan-law 0.5}
tracks (
    {id 1, name Drums, gain -3.098039199714864dB, pan -0.5, solo true, input @audio(4)}
    {id 2, name "Kick \"In\"", parent 1, height 24}
    {id 3, name Bass, gain -12.041199826559248dB, monitor auto, input @midi{device 2, port "in:Keystation 61", name "Keystation 61"}, parent-send false}
)
items (
    {id 10, track 2, kind audio, at 1, length 1, rate 2, fade-in 0.125, fade-in-shape fast-start, lane 1, snap 0.25, pitch -3, color #22c55e, notes "the good one", data {source "Media/kick.wav"}}
)
takes (
    {item 10, lane 5, offset 0, data {source "Media/kick.wav"}, rating down}
    {item 10, lane 6, offset 0.5, data {source "Media/kick b.wav"}, rating 4, markers ({id 1, at 0.25, name hit})}
)
comping (
    {owner @track(2), lanes ((1 "Take 1") (2)), record 2, comps ({id 1, name Best, areas ((0 1.5 1 0 0.25) (1.5 4 2))}), play @comp(1)}
    {owner @item(10), lanes ((5 "Kick A") (6 "Kick B")), play @lane(6)}
)
markers (
    {id 1, at 0.5, name "=START", color #ff8800, lane 1}
)
regions (
    {id 2, start 1, end 9, name "Verse 1"}
)
ruler-lanes ("" "Sections")
sends (
    {id 1, from 1, to @track(3), gain -6.020599913279624dB, tap pre-fx}
    {id 2, from 3, to @hardware{start 2, count 2}, mute true, audio @none}
)
effects (
    {id 1, chain @track(1), effect clap:fts.eq, name EQ, wet 0.5, params ((3 0.75)), state "AAEC=="}
    {id 3, chain @master, effect clap:fts.limit, name Limit, on false}
)
envelopes (
    {id 1, target @volume(1), visible true, points ((0 0.5) (2 1 bezier -0.5))}
    {id 2, target @parameter(1 3), points ()}
)
automation-modes (
    {owner @track(1), mode latch}
)
groups (
    {id 1, name Rhythm, members ({track 1, role lead} {track 3, role follow, modifiers (volume-reverse)})}
)
editing (
    {id 1, name "Kit", detect {crest_db 5, key_under_db 24, retrig_ms 40, sensitivity_db 0, trust "Auto"}, note_map {}, plan (), preset {name "plain", classes ({contains (), detects true, label "Event", order 0, slot_bank 0, splits_members false, tokens ()}), detect {}, group_folders (), key_tokens (), parked (), settings {}}, settings {fills "Skip", grid 8, grid_scan false, lead_ms 5, method "slice", strength 1, sure_ms 15, swing 50, target "Guided", tolerance_ms 3, window_ms 30, xfade_ms 5}, tracks ({track 2, classes ("Kick"), key false, lanes {edit 2, source 1}, reference false, weight 1})}
)
edit-events (
    {group 1, id "k1", at 1.5, class "Kick", confidence 1, flags (), heard "unknown", note "", origin "auto", peak_db 0, take ""}
)
edit-zones (
    {group 1, id 1, end 6, kind "Fill", note "", origin "Manual", start 4}
)
mix-snapshots (
    {id 1, name Verse, head true, scope (3), only (volume pan), strips ({track 3, mix {gain 0dB, pan 0, width 1, mute false, solo false, invert false}})}
)
recall-safes (
    {only ("volume" "automation"), strip 3}
)
fixture-types (
    {name "Par", aliases ("Uking Par"), beam {}, colour {}, confidence "guessed", modes {7ch {channels {channels ((0 "Dimmer") (1 "Strobe")), footprint 7}}}}
)
patch {venue "norco"}
fixtures (
    {chan 1, addresses ({start_channel 1, universe 1}), fixture_type "Par", mode "7ch", placement {orientation {w 1, x 0, y 0, z 0}, position {x -2, y 1.5, z 4}}}
    {chan 2, addresses ({start_channel 8, universe 1}), fixture_type "Par", gel "R02", mode "7ch"}
)
fixture-groups (
    {name "Front", chans (2 1)}
)
focus-points (
    {name "Riser", at {x 0, y 4, z 1}}
)
show {name "Tour"}
cue-lists (
    {id 1, name "Song"}
)
cues (
    {list 1, id 1, name "Open", block false, fade_secs 2.5, number 1, parts ({effect "wave", part "effect"}), values ({chan 1, attr "Dimmer", value 0.8})}
    {list 1, id 2, name "Chorus", block false, fade_secs 0, number 2, parts (), values ()}
)
track-regions (
    {track 2, id 30, division 16, end 4, kind "fill", note "leave the flam", origin "manual", start 2}
)
track-markers (
    {track 2, id 31, name "flam", at 3.5}
)
points-of-interest (
    {id 32, at 6, done false, note "check the snare"}
)
mix-variants (
    {id 1, name "Chorus", active true, blind @, ended false, kept @, matched false, note "", only ("volume" "pan" "width" "mute" "solo" "polarity" "sends" "fx_enabled" "fx_params" "fx_state"), roots (3), variants ({id 1, name "Wide", comments (), lufs @, measurements "", mix {name "Wide", fx {}, master @, only ("volume" "pan" "width" "mute" "solo" "polarity" "sends" "fx_enabled" "fx_params" "fx_state"), parent @, scope (3), sends ({id 2, audio @, from 3, gain 1, inverted false, midi @, mono false, muted true, pan 0, tap "post_fader", to {hardware {outputs {count 2, start 2}}}}), strips {3 {gain 0.25, inverted false, muted false, pan 0, soloed false, volume_locked false, width 1}}}, note "", parent {snapshot 1}, picked false, stars 0, trim_db 0} {id 2, name "Dry", comments (), lufs @, measurements "", mix {name "Dry", fx {}, master @, only ("volume" "pan" "width" "mute" "solo" "polarity" "sends" "fx_enabled" "fx_params" "fx_state"), parent @, scope (3), sends ({id 2, audio @, from 3, gain 1, inverted false, midi @, mono false, muted true, pan 0, tap "post_fader", to {hardware {outputs {count 2, start 2}}}}), strips {3 {gain 0.25, inverted false, muted false, pan 0, soloed false, volume_locked false, width 1}}}, note "", parent {snapshot 1}, picked false, stars 0, trim_db 0})}
)
comp-holds (
    {group 1, kept ({end 2, start 1, take "2"})}
)
key-changes (
    {at 0, key {minor true, root 9, sharps false}}
    {at 8, key {minor false, root 0, sharps false}}
)
chart <<CHART
| Am | F |
| C | G |
CHART
light-safety {on_stop "Hold", panic false, strobe {enabled false, max_hz 2}, venue_ceiling_hz 3}
levelers (
    {track 2, dials {de_breath {amount_percent 100, on true}, de_ess {amount_percent 100, on true}, gate {amount_percent 50, on false}, ride {amount_percent 100, on true}}, expanded false, items {10 {bypass {de_breath false, de_ess false, gate false, ride false}, curves {de_breath (), de_ess (), gate (), ride ({db -3, hold false, t 0} {db 1.5, hold true, t 1})}, item 10, origin 0}}}
)
automation-pools (
    {id 1, length 2, points ({at 0, shape "linear", tension 0, value 0.5} {at 1, shape "linear", tension 0, value 1})}
)
automation-items (
    {id 1, at 4, envelope 1, length 4, loops true, offset 0, pool 1}
)
live-tracks (3)
```

- **Times** are seconds: the contracts keep seconds, not bars.
- **Gains** (a strip's, a send's) are dB when the dB reads back as exactly
  the same gain, with the fewest digits that do; otherwise the exact factor,
  a plain number. Either is accepted: `gain -6dB`, `gain 0.5`. `-infdB` is silence.
- **Pans** are −1 to 1; an effect's wet and parameters 0 to 1; an envelope's
  point is `(seconds value [shape [tension]])`, in its target's own units.
- **An item's data** (its kind's own values; for audio, `source` is the
  media file): quoted is text, `true`/`false` a flag, a bare number a number.
- **The mixer**: a track's and the master's line carry the whole strip
  (`width`, `pan-mode`, `pan-law`, `dual-pan (left right)`, `solo-safe`,
  `parent-offset` beside gain and pan) and a track's look (`color`,
  `icon`); `mixing` is the mixer's settings (default `pan-mode` and
  `pan-law`, `solo-mode`, `exclusive-solo`, the master's `outputs`, the
  `reference` track the mix is compared with) and
  whether groups gang (`ganging`).
- **Effects** are each owner's signal chain. A chain that is one plain
  layer of effects (what every chain was before signal chains) is written
  as `effects` lines, one per block, exactly as before: an old file reads
  as it always did. Any other chain (more layers, modules, macros,
  routing, a plug-in's own name) is one `signal-chains` line, the chain's
  serde form with its `owner` (`{owner {track 1}, name "track 1", lanes
  (…), …}`); the section is written only when there is one. Block ids are
  numbers, unique across the project, as effect ids are. An import edits a
  plain chain block by block (one line changed, one `effects.*` action)
  and replaces any other chain changed whole (`effects.replace_chain`).
- **Groups** are one line per slot (1 to 128): name, `on`, what it links
  (`linked`, every family but the VCA when left out), its members with
  their role, the families where theirs differs (`except ((pan follow))`)
  and their modifiers.
- **Mix snapshots** are one line each, in their order, whole: what they
  cover (`scope`, the tracks and what's inside them; everything when left
  out), what they keep (`only`; everything when left out), each strip's
  mix, sends and effects; `head` marks the one last taken or put back. A
  compare in progress isn't written (the document doesn't keep it either).
- **Timebase**: `timebase` is the project's (`time`, `beats`,
  `beats-position`, `beats-stretch`); a track's line and an item's carry
  their own when they have one. An item on beats has its place in beats
  too (`beats {at 4, length 2}`), which the project keeps.
- **An item's other fields**: each fade's `-shape` and `-curve`, `ruler`
  (`time`, `project`, or `@own{bpm 90, signature 6/8}`), `snap` (seconds
  from its start), `lock`, `group`, `loop`, `reverse`, `pitch`
  (semitones), `preserve-pitch`, `stretch` markers `((position source
  [slope]) …)`, `color` and `notes`.
- **Edit groups** (`editing`): one line per group (its tracks and the
  lanes each is cut between, its link, preset, settings, detection
  settings, note map and plan), then `edit-events` and `edit-zones`, one
  line each, each naming its `group`: so marking one event is one line
  and one action. These are written as the contract's own serde form
  (field names as its `Deserialize` reads them, strings quoted, every
  field there, a field with no value left out): the state is too deep to
  lay out by hand, and this way no field can be missed. A key the type
  doesn't have is refused, not passed over; numbers are written as their
  own type writes them (a cue's `f32` level 0.8 is `0.8`).
- **Recall safes** (`recall-safes`): one line per strip with parts no
  snapshot changes; the master is `strip master`.
- **Lighting**, in the same serde form: `fixture-types` (one line per
  type, its modes and aliases), `patch` (its venue), `fixtures` (one per
  patched fixture: its `chan`, `fixture_type` and `mode` on the line, its
  addresses, hang, label, gel and tags), `fixture-groups` and
  `focus-points` (in order, by name), `show` (its name, profile and
  venue), `cue-lists` (in order) and `cues` (one per cue, naming its
  `list`, in its list's order). A fixture whose type the types don't have
  is refused unless it's unchanged (a venue may load with one, and keep
  it), as is an address past a universe, a group of fixtures that aren't
  there, or a cue the show wouldn't take, each with the contract's own
  reason. A conflict (two fixtures overlapping) is kept: importing forces
  it, as the patch allows. A lighting item's timeline is its item's
  `data`, like any kind's.
- **The rest of the song's state**, in the same serde form, one line per
  thing: `track-regions` and `track-markers` (each naming its `track`),
  `points-of-interest`, `mix-variants` (a group per line, its variants and
  their mixes in it, the active one marked `active true`; an audition in
  progress isn't written and an import leaves it running), `comp-holds`
  (per group, by its folder track), `key-changes`, `chart` (a heredoc when
  it ends with a newline), `light-safety` (the lighting safety rules, one
  line, only when they aren't the default), `levelers` (per track), `automation-pools`,
  `automation-items`, and `live-tracks`. A field with no value is left
  out when its type reads it so, and written `@` when it doesn't.
- **Recording** is one line: the mode (`normal`, or `punch`/`loop` with
  its `start` and `end`, project seconds), where takes go (`lanes
  lowest-free` or `always-new`), the pre-roll in measures and its
  `count-in`, and the hand `offset` in frames.
- **Comping** is one line per owner (a track, or an item's takes): its
  lanes in order `(id name)`, the lane it records to, its comps with their
  areas `(start end lane [fade-in fade-out])`, and what plays (`@lane(2)`,
  `@comp(1)`, or nothing). A track's times are project seconds, an item's
  content seconds. An item's `lane` is the track lane it sits on.
- **Takes** are one line per take: its item and lane, where its content
  starts (`offset`, content seconds), its kind's values, its rating (`1`–`5`
  or `down`) and its marks. Takes are kept in the order written.
- **What a thing is on** is a tag: `@track(1)`, `@input(1)`, `@item(10)`,
  `@master`, `@mastering`, `@monitoring` for an effect's chain; `@volume(1)`,
  `@send-pan(2)`, `@item-pitch(10)`, `@parameter(slot index)`,
  `@other(track "name")`, `@master-volume` … for an envelope's target.
  An envelope's target is a parameter's address (`parameters::Address`);
  any address can be written `@address{holder {track 1}, parameter "volume"}`,
  and one that has a tag is written with it.
- **Not written**: what isn't the document's. Presence and the view (where
  the playhead is, the selection, the zoom) are never saved.

## Adding a kind of state

A contract that adds state to the project (a field in `project::Parts`, or
in a value it holds) needs it in the text, and two checks make sure it gets it:

1. **It won't compile until it's written.** `session-text`'s writer takes
   `Parts` and every value in it apart field by field, with no `..`. A new
   field is a compile error in `session-text/src/write.rs` until it's
   written (values with private fields, `Comping`, `TempoMap`, `Marks`, are
   read through their accessors, so they rely on check 2).
2. **It won't pass until it reads back.** `every_state_the_conformance_suite_reaches_is_kept_by_the_text`
   runs `project-conformance`'s own suite against a holder that records
   every project it passes through, and round-trips each through the text.
   Add the contract's actions to the conformance suite (where they belong
   anyway) and the text is checked against them.

State too deep to lay out by hand can be written as its serde form
(`mirror.rs`: complete by construction, read back through the type's own
`Deserialize`); a line per thing that's edited on its own, so one edit is
one line.

Then, in `session-text`: a section (or fields) in `write.rs`, the same in
`read.rs` (and in `SECTIONS`), what the contracts' rules would drop refused
in `kept` (`lib.rs`), the edit actions in `diff.rs` (in an order the
contract's rules allow; a thing whose edits don't land exactly is removed
and added whole), the property test's generator in `tests.rs`, and the
example above. A new section is the next `version` only if old text would
read differently; a new section with a default is not.

## Scripting it

Edit the text, then import it (or just open the folder: a changed text is
imported on open). Importing compares the text with the project now, thing
by thing, by id:

- the same: no action;
- a field changed: that contract's own edit (`set_volume`, `rename_track`, `move_item` …);
- a line gone: the thing removed, and what hangs on it with it (a track's items, sends, effects, envelopes);
- a line with no `id`: a new thing, given the next free id.

The whole import is one undo step. Text the project can't hold is refused
with the line and column, and nothing changes.

```sh
# Drums 3 dB down (a track at 0 dB has no gain field yet; one that has one, edit it)…
sed -i 's/{id 1, name Drums}/{id 1, name Drums, gain -3dB}/' Song/Song.session
# …a new track, given its id on import…
sed -i 's/^tracks (/tracks (\n    {name "Room mics", gain -9dB}/' Song/Song.session
engine import Song/Song.session        # one undo step; `engine do undo` takes it all back
engine save                            # the new track's id is in the text now
```
