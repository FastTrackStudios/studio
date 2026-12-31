# Prepare a set's songs from their recordings

What each song of a set needs before a rehearsal, and which part of it
Session does by itself.

| Step | How | Check |
|---|---|---|
| Stems of the reference recording | Any separator; name the tracks Kick, Snare, Hat, Bass, Vocals | They start where the recording does |
| The chart, with its meters and its words (`[lyrics lrc]`, a stamp a line) | By hand, or an agent | Its bar count, against the recording's |
| The tempo map and bar 1 | **Tempo from the recording** in the tempo band's menu, or an agent (`docs/session/editing.md`) | The places offered for bar 1, each with its reasons |
| Sections, bar numbers and words on the recording | Come with the map: the chart's own parts move to the same bars | The Lyrics page, playing |

`apps/studio/src/recorded_tempo/tests/set.rs` prepares a made-up set this
way: four, three and six eight, four and three by turns, a count-in, a band
that slows down and an ending that fades. Every bar, number, section and
line of words is held to where it was played.

## Which stems to trust

Two separators were compared over the same five recordings (how alike their
stems are, 1 the same):

| Stem | Alike | So |
|---|---|---|
| Kick, snare, bass, guitar, vocals | 0.92 to 1.00 | Either will do. The beats and bar 1 are taken from these first |
| Cymbals, other drums | 0.15 to 0.50 | Neither is a source for a cue or a chart. They count for less in finding the beats (0.6 of a kick or a snare) |

`kf bench <reference.wav> <estimate.wav>` measures one stem against another.

## A song that is an exception

Say it in the song's own notes, so the next person finds it with the song:

- **Bar 1 isn't the first place offered.** Pick the other: the reasons
  under each say what speaks for it. Two sticks before the band are counted
  in, not bar 1.
- **The snare isn't on 2 and 4.** The check says it doesn't apply, and the
  map stands on the kick and the bass.
- **The recording fades past the written ending, or stops before it.** The
  map follows the recording and the chart keeps its ending. The difference
  is listed with its number of bars.
- **The chart has no meter change where the band has one.** Write it in the
  chart (`T3/4` from that bar on, `!T3/4` for the one bar) and take the
  tempo again: a meter comes from the chart only.
- **Words a bar early or late.** Move the line's stamp in the chart
  (`@5` is the section's fifth bar). They're lit 0.4 s before they're sung.
