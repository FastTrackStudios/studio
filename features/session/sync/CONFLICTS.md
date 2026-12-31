# When two people change one thing at once

Every copy of a session ends up the same. This page says what it ends up as,
row by row, and what each person is told. "At once" means neither had seen
the other's change: a moment apart in one room, or a day apart when somebody
worked without a connection.

- **Both kept**: the two changes are to different parts, and both are there.
- **Later stands**: the two are to the same part. One stays, the same one on
  every copy. Whoever's didn't is told what and by whom.
- **Put right**: a mix would make no sense, so a rule decides.

## Items

| Two people … | Result |
|---|---|
| move one item | later stands, for its whole place: track, lane and time are one person's, never one of each |
| one moves an item, one trims it | both kept |
| change different things of an item (colour, fade, mute, name) | both kept |
| split one item at two places | both kept: every piece either of them made is there, and pieces can overlap |
| one edits an item, one deletes it | **the delete gives way**: the item is there as it was edited |
| add an item each | both kept |

## Tracks and folders

| Two people … | Result |
|---|---|
| one deletes a track; one records, edits or adds something on it, or changes the track itself | **the delete gives way**: the track is back with everything on it, and whoever deleted it is told who was working there |
| one deletes a track nobody else is working on | it's gone; Undo has it back |
| one deletes a folder, one puts a track in it | the folder is back |
| put two folders in each other | put right: the upper of the two is at the top level, the other is inside it |
| reorder tracks | both kept; the same track moved twice: later stands |
| add a track each | both kept |

## Many things in one edit

| Two people … | Result |
|---|---|
| each make one edit of many things (quantise, transpose, nudge a selection), and the two overlap | put right: **one whole edit stands** on what they share, never one grid here and the other there. The rest of each stays |
| one takes back the edit that stood | the other's is there, whole |
| one changes a single thing inside the other's bulk edit | later stands, on that one thing |

## The mix

| Two people … | Result |
|---|---|
| the same fader, pan, mute or send level | later stands |
| different controls of one track | both kept |
| effects added, moved or removed in one chain | both kept |
| two knobs of one effect | later stands, for the effect's state |
| different points of an envelope | both kept |
| one point of an envelope | later stands, its time and its value each |
| put different tracks in a group, or take them out | both kept |
| two comments, or two answers | both kept |

## The tempo map

| Two people … | Result |
|---|---|
| add, move or change different tempo changes | both kept |
| one tempo change | later stands |

## Notes, takes and the chart

| Two people … | Result |
|---|---|
| different notes of one item | both kept |
| one note | later stands |
| rate, tune and mark one take | both kept |
| rename a lane, swipe a comp | both kept |
| comp different stretches of one track | both kept, the first swipe on a track too |
| swipe over each other | later stands where they overlap, the rest of each stays |
| add, rename or move different take lanes | both kept |
| move or add different stretch markers of one item | both kept |
| different chords, or different things of one chord | both kept |
| type in the chart's text | both kept, letter by letter |

## Not the song

The cursor, selections, zoom, solo for one listener and a drag not let go of
are each person's own and are never merged.

## Undo

Undo takes back your own steps. What others have changed since stays, and
the window says what and whose: see
[one undo a gesture](../../project/editing-tools/README.md).

## How it's kept true

- Fields and records merge by themselves (`loro-project/src/lib.rs`).
- Lanes, comps, stretch markers, group members and the tempo map are kept
  part by part: `loro-project/src/parts.rs`. An edit of more than a dozen
  parts at once (markers quantised, a map imported) is one whole value: later
  stands.
- Two things made at once under one number: `loro-project/src/rescue.rs`.
- Deletes that give way, and bulk edits kept whole:
  `loro-project/src/together.rs`. The copy of whoever's work it is writes it,
  as an ordinary change of no step, so every copy agrees.
- What a merge can break and a reader puts right (a folder loop, a missing
  parent): `Tracks::from_tracks` and `ProjectState::from`.

Limits: a delete gives way to work the person did since they opened the song.
Two people working on one track that a third deletes get it back as one of
them had it. When whoever was working never comes back online, nobody puts
the track back, and the item they added waits, unheard, until it's moved.

The tests are `loro-project/src/tests/at_once.rs` (a test a row that needs a
rule), `two_people.rs`, and `project-document/src/tests/collaboration.rs`.
