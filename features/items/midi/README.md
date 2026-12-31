# MIDI items

MIDI is a first-class item kind (`midi-item`, kind `"midi"`). There is no
click, guide, chart or video kind: a click, a spoken count, the spoken
section cues and a chart are all **MIDI items**, told apart by a `role` in
their item data. The facts about them that aren't notes are kept as data on
the same item.

| Crate | Kind | What it is |
|---|---|---|
| `midi-item` | contract | a MIDI item's content (notes with their spelling and notation, channel messages, note expression, sysex, text, key and notation events, in ticks) and its edits (the editor's, the editing tools', and those over several items), each with its refusals |
| `midi-item-document` | impl | the kind's document part: which stored items are MIDI items the engine can play |
| `midi-conventions` | library | the note numbers, velocities, text events and data keys below, as typed values |
| `midi-item-player` | impl | the kind's player part: a track's MIDI items as `foundation/midi` events on the exact frame |
| `midi-audition` | contract | notes heard while they're edited, and items heard alone: live, never in the project. Every ask says all that sounds, so what's left out ends, and each ends by itself within 10 seconds |
| `click-instrument` | impl | the click's sound for the click as MIDI, until a track can hold an instrument |
| `note-map` | contract | what notes are called: a track's or an item's named rows (name, colour, group, shape, what a drawn note starts as), notes rewritten from one map to another by what each row plays, and other editors' plain text name files |
| `note-map-library` | library | the maps that come with the app, as data files: kits, a key switch layout, the click and the guide |
| `play-surface` | library | a keyboard to play from the screen or the computer's keys: which note is where, chords, a kit's pads, and what is held and sent |
| `play-surface-view` | ui | that keyboard drawn: the same on a desktop and a phone |
| `midi-editor-view` | ui | the MIDI editor, made new: the piano roll of the item in front, the others selected behind it (keys and notes named by the spelling rule, a bar and beat ruler on the item's ruler), its velocity and controller lanes; every gesture one action here, from a pure function in its `model` (bindings in its `GESTURES`, names for scripts in its `POINTING`) |

The player is at the end of this page.

## Positions and tempo

A MIDI item's positions are **ticks, 960 to the quarter note**, counted from
the start of its content. Which quarter notes those are depends on the item's
`ruler` (in the `timebase` contract):

- **The project's tempo** is the usual case. Content plays faster when the
  song does.
- **The item's own tempo and meter** is REAPER's `IGNTEMPO 1 <bpm> <num>
  <den>`. Its inner beat grid stays put whatever the song's tempo does, and
  `Ruler::own_map` is its own ruler.

Where the item itself sits when the tempo changes is its **timebase** (time;
beats; beats, position only; beats, auto-stretch), inherited item → track →
project. The table is in `features/project/tempo/timebase/src/lib.rs`.

## How a MIDI item is stored

Each event is one field of the item's data, so two people editing two notes
both keep their change:

| Field | Holds |
|---|---|
| `length` | the content's length in ticks (0: up to its last event) |
| `note:<id>` | `start length pitch velocity channel muted release`, then its spelling if it has one (`0 960 61 85 0 0 64 Db`) |
| `notation:<id>` | the note's notation events, `kind name values…` with ` | ` between them, each word percent-escaped (`articulation staccato | custom keyflow.push '`) |
| `event:<id>` | `<at> cc|bend|program|pressure|poly <channel> <shape> <values…>`, `<at> expression <note> <dimension> <value>`, `<at> sysex <hex>`, `<at> text <meta type> <text>`, `<at> key <sharps> <minor>`, `<at> notation <kind> <name> <values…>` |

## Notation

REAPER's notation editor keeps notation on MIDI notes; so does a MIDI item
here, natively.

- **A note's spelling** (`Note::spelling`): which letter and accidental the
  pitch is written as. C# and Db are one key and two spellings. A note
  with none is spelt by the `spelling` crate's rule (`features/music/key/
  spelling`); one set is a person's choice and is never rewritten. It must
  name the note's pitch (`WrongSpelling` otherwise). A transposition moves
  it by the interval: up a major third, Db becomes F and C# becomes E#.
  A semitone count alone is read as `Interval::for_semitones` says (the
  tritone as an augmented fourth; so G# down one is F##), and
  `transpose_notes_by_interval` names the interval exactly. Past a double
  sharp or flat, the next letter is used.
- **A note's notation events** (`MidiItem::notation`): articulations,
  ornaments, dynamics, text, fingering, and **custom events** (a name and
  values: a tool hangs its own data on a note without changing the
  contract; the chart's are `keyflow.*`). They follow their note through
  every edit that keeps it (move, resize, velocity, quantize, mute,
  channel); the attack keeps them when a note is split; a join keeps
  both notes' notation; a removed note takes its notation with it.
- **Notation at a place**, on no note: `Body::Notation` events.
- Actions: `set_note_spelling`, `clear_note_spelling`,
  `transpose_notes_by_interval`, `set_note_notation`, `add_note_notation`,
  `clear_note_notation`; notation at a place through `add_events`,
  `set_event`, `remove_events`. A notation event needs a name
  (`EmptyNotation`).
- An item stored before notation existed loads as it was: no spelling, no
  notation (`notation_tests.rs`).
- **From REAPER** (`rpp-to-project`): its type-15 notation texts, `TRAC …`
  at a place and `NOTE <channel> <pitch> …` on a note, become this
  notation; a word REAPER has that this doesn't is kept as a custom
  `reaper.<word>` event, and a text that wouldn't write back exactly is
  kept whole. How REAPER stores a note's displayed spelling isn't known
  for certain from any file in the tree, so it isn't guessed: it comes
  through as a custom event, unchanged.

Any other field belongs to whoever wrote it and is left alone by every MIDI
edit. That is the session data a chart or a guide keeps: below.

## The editing tools

Each tool is one `midi_item` action with its rule and its refusals
(`src/rule.rs`), its arithmetic pure functions in `midi_item::tools`
that a MIDI effect can call too. Every one takes the notes it edits by id.

| Tool | Action | From |
|---|---|---|
| quantise to a grid with swing, strength (iterative is a strength), what moves (starts, ends, lengths), a range ("only within", "leave within") | `quantize_to` | Logic's Q-swing, Cubase's iterative quantise and range, REAPER's quantise window |
| quantise to a groove (timing, velocity and length each with a strength); a groove learnt from notes (`Groove::extract`) | `quantize_to_groove` | Ableton's groove pool, Logic's groove templates |
| stretch about an anchor; one length; scaled lengths; overlaps trimmed; lengths to whole grids | `stretch_notes`, `set_note_length`, `scale_note_length`, `trim_overlaps`, `fix_lengths_to_grid` | REAPER, Cubase |
| strum (spread, up, down or alternating, curve, velocity tilt, seeded jitter) | `strum_chords` | Cubase's and Bitwig's strum |
| invert about a pitch or a scale degree; pitches reversed; retrograde | `invert_notes`, `reverse_pitches`, `retrograde_notes` | Cubase's Logical Editor presets, Dorico |
| transpose in a scale; snap to it; stack chord tones in it; invert chords; drop voicings | `transpose_in_key`, `snap_to_scale`, `add_chord_tones`, `invert_chords`, `spread_voicing` | Ableton's scale mode, Cubase's chord tools |
| velocity limited, curved (a lane's curve shapes), accented every nth grid point | `limit_velocity`, `curve_velocity`, `accent_grid` | Logic's MIDI Transform, REAPER |
| split at ticks or at the grid; glue across gaps; duplicates (flams) removed | `split_notes_at`, `split_notes_at_grid`, `glue_notes`, `remove_duplicate_notes` | REAPER, Cubase |

- **Refused whole**, never clamped: a pitch a tool would move past 0 to
  127 refuses the edit (no note moves), as transposing does. A bad grid,
  strength, factor or shape is `BadAmount`; a scale with no steps
  `EmptyScale`, a groove `EmptyGroove`; a pitch a scale tool needs in the
  scale and isn't, `OffScale`.
- **Spelling**: a tool that moves a spelt note moves its spelling by the
  interval it moved it, as a transposition does; in a seven-note scale it
  is written on the scale degree's letter instead (a spelt B two steps up
  C major is D). A note the rule spells stays the rule's.
- **Not actions**: unquantise is undo (notes recorded to a grid keep when
  they were played: below); compressing and expanding velocity
  is `scale_velocity` (about a pivot); random velocity is `humanize` with
  no timing; "fit to next" is `legato`.

## Recording into an item

`recording.midi_merge` (the Record toolbar's MIDI menu) says where a
recorded pass goes: its own take, or the unlocked item playing there, which
keeps its notes (`overdub`), loses those in the span recorded (`replace`) or
only those where something was played (`touch_replace`). A pass is one edit
of the item, so one undo.

- **Input quantise** (`recording.input_quantize`: grid, swing, strength)
  moves notes as they're recorded. Each keeps when it was played as a
  `session.played` event of its notation, in ticks from where it's written:
  `midi_item.restore_played` ("As played" in the quantise panel) puts it
  back, also after another quantise; `forget_played` lets go of it.
- **Capture** (`recorder.capture_recent`): the last five minutes heard on
  the MIDI inputs are kept whether or not anything records. The last phrase
  goes on its track where it was played; with the transport stopped, at the
  playhead's bar, its beats guessed and put on the project's.
- **As it's played**: `recording::LiveNote` is what the recorder has so far.
  The editor draws it; the item has it when the recording stops.
- **Step input** (`midi_editor.set_midi_step`, Shift+I): a chord played is
  written at the edit cursor, a grid cell long, once its last key is let go.
  Rest, Tie (`t`) and Back are the editor's buttons; Delete with nothing
  selected is Back.

## Written notes

How a note is written is its notation (`midi_item::Written`), apart from
when and how long it plays; a note with none is written as it's played.

- **Voice, staff, written length, marks**: `set_notes_voice` (1 to 4),
  `set_notes_staff` (a grand staff's upper or lower), `set_notes_written`
  (a length and a place other than what's played) and `mark_notes` (an
  articulation or a dynamic). None changes what's heard. They're kept as
  `score.voice`, `score.staff`, `score.length` and `score.start` events of
  the note's notation, so they go wherever its notation goes.
- **The staff over the roll** (`midi_editor.set_midi_staff`, Shift+W): the
  same notes, engraved for the instrument the track is named for. Its
  presses are the roll's gestures, on the same notes and selection. A drag
  up or down goes by lines and spaces, in the key written there. The Marks
  panel writes what's selected.
- **As a file**: `read.get_score` answers an item's MusicXML.
- A staff is engraved on one rhythm: voices that differ are drawn as chords
  tied together. The MusicXML has each voice on its own.

## Several items at once

The editor opens every MIDI item selected. One is in front, the others are
dim behind it in their tracks' colours; `midi_editor::ItemSet` says which is
in front, hidden and locked, and the panel's dials whether they're edited
together, what a press on an item's name does, and whether an item grows
with its last note.

- `midi_item::Together` is the several as one content, on the first item's
  ticks: another item's note is at the tick that plays when it does,
  whatever its ruler, rate or place.
- **`edit_items`** makes any edit over several items as one action: one
  undo step, refused whole. A note goes back to the item it came from; a
  new one is the first item's.
- **`move_notes_to_item`** takes notes to another item, or copies them,
  to when they played. `NoBeats` refuses an item with no beats to be on.

## Long items

100,000 notes in an item stay quick to edit (#899; numbers in `PERF.md`).
The view asks an index for the notes near the screen and draws those. A
drag applies its edit to those and to the notes held, when the edit reads
no others (`model/gesture.rs`, `reads_only`). Far out, notes under 3 px that
are neighbours on a row are drawn as one (`model/dense.rs`), on the pack's
`editor.note.density` page.

## Edited where it lies

One MIDI item at a time can be edited in the arrangement itself: Shift+E with
it selected, or "Edit notes here" in its menu. It's the editor's own component
(`MidiEditor`, its `inline` set) in the item's body, so the selection, the
grid, the tools, the row names and every gesture are the editor's, and each is
the same action. What differs:

- **Across** it lies where the arrangement has the item, at the arrangement's
  zoom; the wheel over the notes is the arrangement's.
- **Down** it shows its notes and a little room. The wheel over the keys
  scrolls the rows (with the editor's row zoom keys, shows fewer or more);
  double-click the keys and they fit again (`set_midi_inline_rows`).
- **No velocity lane**, so Alt and drag a note up or down for its velocity
  (`midi.inline.note` in the mouse map).
- **The item's name** over it is still the item's: drag it to move the item,
  double-click it for the full editor. So does "Editor" at its right; × or
  Escape leaves it.

The arrangement (`timeline-view`) knows none of this: its `inside` slot says
where an item's body is and keeps the presses there from being its own.

## Roles

`role` is one of `click`, `count`, `guide` or `chart` (`midi_conventions::Role`).

A generator writes items with its role and clears only items with its role.
These are old Studio's guide scopes (`engine-domain/src/guide/mod.rs:38`),
which cleared whole tracks named Click, Count and Guide. A MIDI item with no
role is ordinary music.

All the old references below are at `6985ad98f`.

### Click: `role = click`

The click comes from `engine-domain/src/guide/engine/midi.rs:7-11` and `:229`.

| Note | What |
|---|---|
| 60 | first beat of a bar (velocity 112) |
| 61 | beat (velocity 96) |
| 62 | eighth |
| 63 | sixteenth |
| 65 | triplet |

- Trigger notes last a sixteenth (240 ticks), or half the gap to the next
  note if that is shorter.
- An automatic click plays eighths below 75 bpm.
- The click track's sampler turns notes into sounds. Its kit is old Studio's
  `ClickSound`: Blip, Classic, Cowbell and others, with files
  `Click/<Sound>/<Sound>-{Accent,Quarter,Eighth,Sixteenth}.wav`.

### Count-in and spoken count: `role = count`

- Notes 72 to 79 say "one" to "eight" (`midi.rs:14`).
- A count note that lands under a spoken cue (within 1 ms) keeps velocity 1,
  so the cue is heard instead (`midi.rs:125-146`).
- The samples are `Counts/<voice> - <n>.wav`.
- REAPER's pre-roll is 1, 2, 4 or 8 bars, so a count-in is rounded up to one
  of those (`engine-domain/src/count_in.rs`). That rounding is the
  generator's job, not the representation's.

### Spoken section cues: `role = guide`

| Note | Cue | Note | Cue | Note | Cue |
|---|---|---|---|---|---|
| 84 | Verse | 91 | Post-Chorus | 98 | Turnaround |
| 85 | Chorus | 92 | Breakdown | 99 | Refrain |
| 86 | Bridge | 93 | Interlude | 100 | Rap |
| 87 | Intro | 94 | Tag | 101 | Acapella |
| 88 | Outro | 95 | Ending | 102 | Exhortation |
| 89 | Instrumental | 96 | Solo | | |
| 90 | Pre-Chorus | 97 | Vamp | | |

- The samples are `Guide/<voice> - <name>.wav`.
- A text-to-speech cue (old key `tts:<text>`) is a `Cue` text event (FF07)
  holding that text, at the cue's tick.
- **Where old Studio disagrees with itself.** `features/music`'s
  `chord-chart/src/guide/midi_map.rs` (from the old `keyflow-proto`) has
  Turnaround on 101 and no note for End. The table above is the guide that
  plays today, and its sample library is keyed by these notes, so it wins.
  The music copy should follow it when its generator is ported.
- Old Studio's click velocities also differed: `keyflow-lang`'s
  `ClickScheduler` used 127 and 100, `engine-domain` used 112 and 96. The
  same reasoning picks 112 and 96.

### Chart: `role = chart`

A chart is **reflected as MIDI**: write an orchestra part and the chart
follows from it. A chart's MIDI item holds the following, following
`engine-domain/src/keyflow/from_chart.rs:353-395`.

- **Chords.** One note per chord tone on channel 0, velocity 85. The root is
  in octave 4 (MIDI 60 to 71) and the intervals stack above it. Rests are
  silent; pushes and pulls move the start.
- **Chord symbols.** A `Text` event (FF01) at the chord's start, such as
  `Ebmaj7`. Old Studio wrote the symbol as the chord's item label, one item
  per chord. Here it is one item, with a text event per chord.
- **Sections.** A `Marker` event (FF06) with the section's name as the chart
  spells it (`VS`, `CH`, `PRE-CH`, a custom name), which the old MIDI chart
  importer already reads (`keyflow-lang/src/midi/import/midi_import.rs:117`).
  The sections are also regions on the project's section lane, as old
  Studio stamped them (`marker`'s; lane 1 `SECTIONS`, abbreviations from
  `section_type.rs:215`).
- **Key changes.** A key signature event (FF59, −7 to 7 sharps, major or
  minor), plus a `Text` event `KEY: Eb major` for the full name. The old
  importer reads `KEY: Em` (`midi_import.rs:1604`). The **key track** is
  `features/music`'s, not the project's.
- **The chart's source.** The item data field `chart:source` holds the
  `.kf` text. In old Studio this was project ext state `FTS`/`chart_text`
  (`setlist/service/mod.rs:57`). The rewrite's project has no per-project
  key/value store (its `lib.rs` lists ext state as not here yet). The chart
  item's own data is per item and already stored one field per fact, so it
  holds the source and nothing new was added to `project`.
- **Song start and end, count-in.** These are markers (`SONGSTART`,
  `SONGEND`, `COUNT-IN`, `=START`, `=END`), which are `marker`'s, as old
  Studio had them (`from_chart.rs:134-140`).
- **Lyrics.** `Lyric` events (FF05) at each syllable's tick.

**The chart's notation** (`features/music/chord-charts/chart-midi`): every
chord tone is spelt (the root as the chart wrote it, the rest by the
chord's quality); on the chord's root note, its written rhythm, push or
pull and marks; at places, the bar lines and meters, section headers,
rests and spaces, cues, dynamics, hairpins, tempo changes, the title lines
and settings; the lyric lanes as lyric events; a melody as spelt notes on
channel 1 up. Reading it back writes the chart's `.kf` text: the same
chart, for every chart of the owner's two setlists (`just charts`,
`features/music/CHARTS.md`). The notes are the truth: a chord whose notes
moved is renamed on its new root, one whose notes got shorter is written
with the length they have.

To port a generator (guide, click, chart → MIDI), write an implementation
that builds `midi_item::MidiItem`s with `midi_conventions` and adds them
with the item and MIDI item actions.

## The player

`midi-item-player` turns ticks into frames on the control side, through
each item's timebase and ruler (`timebase::Placed::time_of_content_beats`)
and the tempo map, handed to it as a value in `item::Song` with every
`ItemPlayer::follow`. The processor only sends what the schedule says, on
its frame. Notes end at the item's end and at each lap of a looped item;
every sounding note ends on a stop, a seek, a loop going round, and when an
edit mutes or removes it. A note at 1.000 s lands on frame 48,000 at 48 kHz
in blocks of 32, 64, 100, 256, 1,000 and 1,024 (`tests/play.rs`).

Where a track's MIDI goes is `project-graph`'s: to the track's MIDI outlet,
and into the first effect slot that takes MIDI (an instrument); with none,
a track holding the click (`role = click`) gets the built-in click
instrument, so the click as MIDI is heard (`apps/studio/engine-assembly/src/tests/midi.rs`).

Still missing:

- Sysex and note expression aren't sent: `foundation/midi`'s event is three
  bytes. Carrying them needs a wider event (a sysex is any length; an
  expression is a note id, a dimension and an `f64`), most simply a second
  media kind beside `Midi` for CLAP/VST3 note expression.
- Chasing: a seek into the middle of a note doesn't start it.
- A track's MIDI isn't muted with its fader.
- The SMF round trip of keyflow's four `.mid` files (`parity/project.md:610-623`).
