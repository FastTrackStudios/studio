# The golden session: Unbreakable

**Unbreakable** is a song by Crescendum, the owner's band: his own
recording. This folder is the session as old Studio last saved it
(`unbreakable.comped.session`, 2026-11-25), opened by the rewrite's own
importer (`old-session`) and written as the rewrite's session text. Every
picture, clip and bench in the tree is made from it.

**The audio is not here.** Nothing in this folder is sound: no WAVs, no
proxies, no compressed copies. The recording stays on the owner's drives.

| File | What it is | Size |
|---|---|---|
| `unbreakable.session` | the whole session as session text: 139 tracks, 25,334 items, the comps, the sections, the mix the importer carries | 11.9 MB (about 1.4 MB as git stores it) |
| `scores/` | the orchestra's three scores (MusicXML) and the scripts that wrote the Fanfare and the Ode | 2.2 MB |
| `harmony.txt` | the harmony the keys and synths follow, a bar a line, read from the bass's audio | 3 KB |
| `Peaks/**/*.reapeaks` | the waveforms of the 143 files the active takes play: REAPER's peak format, its middle and coarse levels only | 2.4 MB |

## What it shows

All of this is carried from the session as it was; nothing is rebuilt.

- **Drums, comped and edited.** Each kit mic (`In`, `Out`, `Trig`, `Top`, `Bottom`, `T1`–`T4` and their triggers, `OHs`, `Hi Hat`, `Ride`, `Rooms`) has its takes in 33 take lanes, two comps (`COMP`, 21 areas, and an earlier `C1`), and an `EDIT` lane: the comp, quantized into 1,315 slices, which is what plays. `COMP` is the same on every mic: one comp across the kit, section by section from takes 30, 26, 33 and 6 (the tom triggers have the same areas, their lanes numbered one off). Group 16 links the kit for record-arm and media edits.
- **Bass.** `Clean` (3 takes, a 2-area comp), `Harmonics` (2 takes) and `Crunch` (7 takes, a 16-area comp).
- **Guitars.** Clean, Rhythm, Lead and Lead Harm doubled left and right, and Solo, each a Main and DI pair grouped for edits, with their takes and comps.
- **Vocals.** Lead Vocal, Scream and Lead Vocal Oct with their takes and comps.
- **Song.** 160 BPM in 4/4, D minor (set here: his guitar plan's key; the session had none), 14 sections as regions (IN to OUT) and the whole song as one more, the bus tree.

### Added here (not his recording)

- **Keys and synths, made up.** His sessions of Unbreakable have no keys or synth part, so `just golden` writes one. It follows the song's sections and its harmony (`harmony.txt`: each bar's strongest pitch class in the bass's playing audio, YIN, fitted to D minor, the key his guitar plan names; a reading, not his chart). **Piano** (folder Keys) in both hands, with a sustain-pedal lane (CC 64), out in the solos. **Pad** and **Arp** (folder Synth), with a mod-wheel lane (CC 1) and a filter lane (CC 74). One MIDI item a section on each track, velocities that lean on the downbeats, each item in D minor.
- **The chart, made up.** His session has no chart and no lyrics (no chord chart or words anywhere in it, his RPPs included), so `just golden` writes the song's chart (`rebuild/chart.rs`): the chart a song nobody charted shows (`chart_reader`'s generated one: every section on the ruler, a bar a line on the tempo map, the Fanfare's meters), each of the song's bars carrying `harmony.txt`'s chord. The Chart panel draws it; the Lyrics panel has none to show.
- **The full orchestra**, after the song, in an Orchestra folder in score order: Woodwinds (Flute, Oboe, Clarinet, Bassoon), Brass (Horns, Trumpet, Trombone, Bass Trombone, Tuba), Percussion (Timpani, Orchestral Percussion), Harp (Going Home has one), Strings (Violin 1, Violin 2, Viola, Cello, Contrabass). Two scores, each in its own region with its own tempo and keys, read by `rebuild/score.rs` (MusicXML into MIDI items):
  - **Fanfare** (`scores/fanfare.musicxml`, written by `scores/fanfare.py`): eight bars written here, between the song and the Ode, changing meter: 4/4, 3/4, 2/4, 6/8, 4/4. The tempo map has a point at each change.
  - **Ode to Joy** (`scores/ode-to-joy.musicxml`, written by `scores/ode-to-joy.py`). Beethoven's theme from his Ninth Symphony (1824), which is in the public domain everywhere. The orchestration is ours, not his: 24 bars at 120 so that every instrument plays, D major then F major, with slurs, eighth-note triplets (Violin 2, Viola), staccato, tenuto, accents, marcato, fermatas, timpani rolls, `p`/`mf`/`ff` and hairpins, Violin 2 divisi (`div.`/`unis.`), the horns in two voices, and clarinet, trumpet and horns written transposed. Every instrument plays; none is silent.
  - **Going Home** (`scores/going-home.musicxml`). The owner's own arrangement, used with his leave and kept without its lyrics. It plays on the instruments it uses, the harp included. Its choir (`S-A`, `T-B`) and rhythm-section (`R.S.`) parts have no orchestra track and are left out.
  - Each track's notes are cut into items a phrase long (8 bars, 16 for Going Home). Notes keep their spelling, sounding at concert pitch, and their notation: articulations, ornaments and dynamics as such; slurs, tuplets, voices, the part a note is from and hairpins as `score.*` events.
- **Their instruments are placeholders.** Each track plays the built-in synth (`fts:synth`) with a patch shaped toward the part, named `Grand Piano (awaiting pack)`, `Warm Pad (awaiting pack)`, `Pluck Arp (awaiting pack)`. When the instrument packs exist (#831, #988, #996), the swap is one chain replacement a track.

`cargo run -p golden-session --example inspect [-- <track name>]` prints each track's lanes, comps, the lane or comp that plays, and its items by lane.

## The peaks

A peak file is a coarse picture of a recording, not the recording: for
every window of samples, the highest and lowest value. These keep two
windows: 20 a second and 1 a second. Nothing can be played back from them.

Left out, to keep the folder small:

- **The fine level** (300 a second, 34 MB for these files). Only a close
  zoom draws from it; at that zoom the arrangement draws the 20-a-second
  level.
- **Files no active take plays** (651 of the 794 the session names: other
  takes, lanes no comp area chooses, muted items). They draw with no
  waveform.
- **REAPER's extra sections** after its three levels (spectral data, most
  of each file's bytes).

## Opening it

With no audio anywhere, the session opens and draws: tracks, items, comps
and waveforms from these peaks. Its items' media is offline, so it doesn't
play.

On a machine that has the recording, set `GOLDEN_MEDIA` to the song's folder
(the one holding `Media/`, with the sibling song `set in stone` beside it,
where the drums were tracked). The items' media ids (`Media/…`,
`../set in stone/Media/…`) are found there and it plays.

## Rebuilding it

`just golden` rebuilds this folder from the source session on a machine
that has it (`GOLDEN_SOURCE` names another). It copies the source into
`target/golden-build`, opens the copy, and reads each played file's own
peak cache beside the media. It never writes to the source. The same
source gives the same bytes. A test (`golden-session`'s
`the_committed_fixture_is_what_the_importer_makes_today`) checks the
committed files against a fresh import when the source is there, and says
why it skipped when it isn't.

## What the import doesn't carry

From `just golden`'s report:

| Not carried | Count | What it is |
|---|---|---|
| plug-ins no host loads | 246 | old Studio's own effects (FTS Comp, EQ, Saturate, Reverb…): their slots and raw state are kept, but nothing plays them yet |
| take volume envelopes | 2,519 | the levelled drum hits' stroke-by-stroke gain |
| item gain above +12 dB | 4,233 | held at the most an item has |
| unplayable items | 162 | lengths, offsets or fades no item can have: left out |
| extension state | 65 | the chart, cues and other extensions' data: not in this text (no lyrics) |
| no audio | 11 | empty items |
| other | 5 | one feedback send, the history, ruler lanes, take markers |
