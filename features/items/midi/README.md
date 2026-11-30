# MIDI items

MIDI is a first-class item kind (`midi-item`, kind `"midi"`). There is no
click, guide, chart or video kind: a click, a spoken count, the spoken
section cues and a chart are all **MIDI items**, told apart by a `role` in
their item data. The facts about them that aren't notes are kept as data on
the same item.

| Crate | Kind | What it is |
|---|---|---|
| `midi-item` | contract | a MIDI item's content (notes, channel messages, note expression, sysex, text and key events, in ticks) and the MIDI editor's 28 edits, each with its refusals |
| `midi-item-document` | impl | the kind's document part: which stored items are MIDI items the engine can play |
| `midi-conventions` | library | the note numbers, velocities, text events and data keys below, as typed values |
| `midi-item-player` | impl | the kind's player part: a track's MIDI items as `foundation/midi` events on the exact frame |
| `click-instrument` | impl | the click's sound for the click as MIDI, until a track can hold an instrument |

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
| `note:<id>` | `start length pitch velocity channel muted release` |
| `event:<id>` | `<at> cc|bend|program|pressure|poly <channel> <shape> <values…>`, `<at> expression <note> <dimension> <value>`, `<at> sysex <hex>`, `<at> text <meta type> <text>`, `<at> key <sharps> <minor>` |

Any other field belongs to whoever wrote it and is left alone by every MIDI
edit. That is the session data a chart or a guide keeps: below.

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
instrument, so the click as MIDI is heard (`apps/studio-engine/tests/midi.rs`).

Still missing:

- Sysex and note expression aren't sent: `foundation/midi`'s event is three
  bytes. Carrying them needs a wider event (a sysex is any length; an
  expression is a note id, a dimension and an `f64`), most simply a second
  media kind beside `Midi` for CLAP/VST3 note expression.
- Chasing: a seek into the middle of a note doesn't start it.
- A track's MIDI isn't muted with its fader.
- The SMF round trip of keyflow's four `.mid` files (`parity/project.md:610-623`).
