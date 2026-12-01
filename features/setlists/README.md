# Setlists

Songs, setlists, and playing a setlist in the engine. Setlists and songs are
**plain files in folders**; Studio reads and writes them through the file
system and nothing else. Where the folders are is configuration
(`shared/studio-config`): point them inside a synced folder, on a USB stick,
or at a bare directory; it works the same. Whether a sync has finished is the
sync's business: Studio only asks whether a song's folder is present and
readable. Nothing here depends on any `drive-*` crate.

Setlists and songs are **not** project document state: nothing here is in a
session's history. (Applying an entry's key or a hearing to the song open in
the engine is a step in *that song's* history, undoable there, saved only if
someone saves the song.)

| Crate | Kind | What it is |
|---|---|---|
| `songs/song` | contract | A song (id, title, artist, writers, CCLI, session folder and arrangements by relative path, key, tempo, length, tags, energy, colour, notes, chart) and the library: put, remove |
| `setlists/setlist` | contract | Setlists (details, entries: songs with this set's key/arrangement/tempo, sections, items; notes, colour, stop or segue), series, every setlist action; playing one (`Stage`, `PerformAction`); the `SetlistStore` and `SetPerformer` services |
| `setlists/setlist-files` | impl | The files (Styx, like `.session`) and `FolderStore`; old Studio's `.setlist` files mapped |
| `setlists/setlist-fake` | fake | A store in memory |
| `setlists/setlist-conformance` | conformance | What every store and every performer promises |
| `performing/set-performance` | impl | `Performer`: a setlist played in the engine, hand-overs through `set-playback` on the sample |
| `shared/studio-config` | library | Where the folders are, and the local person's name: defaults, a config file, the environment, worked out by one function |

Accounts are in `features/session/accounts` (contract `account`).

## The files

A **song** is `<its folder>/<name>.song`, beside its session: the song's facts
travel with its recording, so copying a song's folder to another library
copies the song. Paths in it are relative to its folder. A session folder with
no song file is a song too, named for its folder (old Studio's songs were just
session folders), so an existing folder of sessions is a library with no setup.

```text
// A song: Studio reads and writes it. Paths are from this file's folder.
version 1
id know-me
title "Know Me"
artist "JT"
writers ("JT" "Cody Wright")
ccli "7012345"
session "."
arrangements (
    {name "Live", session "Live"}
)
key Em
tempo 72
length 245.5
tags ("worship" "ballad")
energy 3
colour #ff8800
chart "Know Me.kf"
notes "Capo 2 for the acoustic.\nBreak after the bridge."
```

A **setlist** is `<name>.setlist` anywhere under the setlists' folder. It names
songs by id (with the title as it was, shown when the song isn't here), never
by place, so it opens wherever the songs' folder is:

```text
// A setlist: Studio reads and writes it. Songs are named by their id.
version 1
id main_2026-12-06
name "Sunday Morning"
date 2026-12-06
starts 10:30
call 08:00
venue "Main Hall"
size 4
colour #3366ff
series main
notes "Communion Sunday"
entries (
    {id 1, section "Top Set"}
    {id 2, song know-me, title "Know Me", arrangement "Live", key D, transition segue, colour #ff0000, notes "Pad in from the welcome"}
    {id 3, song drive-to-la, title "Drive To LA"}
    {id 4, item break, title "Offering", length 300}
    {id 5, song sleeptalker, title "Sleeptalker", key F#m, tempo 128.5}
)
```

A **series** is `<id>.series` in the setlists' folder (`days (sunday wednesday)`).

Every file: a `version` line, one field a line in a fixed order, defaults left
out, ids written in the text; read back exactly (round-trip and property
tests); refused with the line and column of what's wrong. A file that doesn't
read is a `FileProblem` beside everything that did; a song whose folder isn't
on this disk is `NotHere` on its entry; neither stops a setlist loading.
`FolderStore` reads the folders again on every call, so what another machine
synced in (or a person edited) is what's answered.

**Old setlist files** (`# id: …`, one song a line, acts as comments, `= Title`,
`@Arrangement`) load through `setlist-files::old` (old `setfile.rs` and its
tests, ported): path lines find the song by its folder under the songs' root,
`= Title` lines by title, id lines by id. A file in the old form is rewritten
in this form only when it's changed, its old text kept once beside it as
`<name>.setlist.v0`, so nothing the owner has is lost. (Until the swap, old
Studio can't read a setlist the rewrite has changed: change shared setlists
from one Studio at a time.)

## Where the old model was changed, and why

- **Files, not Drive documents.** Old Studio kept the library, each setlist and
  the org's index as Loro documents in Drive (`studio:library`,
  `studio:setlist:<id>`, `studio:sets`). Here they are text files in two
  folders (the owner's decision). There's no index document: the setlists are
  the files, listed by reading the folder.
- **A song's file lives with its session.** The library's face was a map in
  one document, keyed by a slug; here each song is a small file beside its
  session, its id written in it, so moving or copying the folder keeps it whole.
- **One setlist shape.** Old Studio had two: setlist *files* (songs by line,
  acts as comments) and setlist *documents* (entries with kinds and
  overrides). Here there's one: the document's shape (entries that are songs,
  sections or items, each with notes, colour, key, arrangement, tempo) written
  as a file; old files map into it.
- **Transitions are typed.** Old `Entry::transition` was free text ("a segue,
  a pad under the prayer, a stop"); here it's `stop` or `segue`, because the
  engine acts on it (a segue rolls on even with roll-on off). Anything else
  goes in the entry's notes.
- **Entries have numbers, not string ids.** Unique within the setlist, kept
  across moves; the next is one past the highest.
- **Move is "to a place".** Old Studio had `move_by` (±n) and `move_before`;
  `MoveEntry { to }` covers both and old `SESSION_SONG_SET`'s `to`.
- **Not carried here:** a set's band and seats, rehearsals, the calendar,
  sharing a set with another org, and a song's sharing (all were Drive
  documents and Drive projects; they belong with organisations and the
  calendar, not in a setlist file); the per-org "use" of a song (its org
  defaults) and `resolve`'s lookup order (an entry's override, then the song);
  `# org:` lines (where a setlist's file is says whose it is now); the
  library's `ready` letters (derived: chart, lyrics, stems, tempo map are in
  the session).
- **Playing.** Old `STUDIO_SET_PLAY`/`STUDIO_PLAYBACK`/`STUDIO_NEXT`/… drove a
  web player, and the engine's `SESSION_SONG*` its own set; here both are one
  `PerformAction` set on the engine. `PlaySetlist`/`StopSetlist` are new: the
  set must know it's playing for roll-on to queue the next song.

## Playing a setlist

`Performer` (in `set-performance`) loads the current song's session as the
project, in the entry's key (`song_key`'s whole-song change, which moves the
pitched items and the chart; from the session's key, else the song file's),
heard by stems or by reference (old `SESSION_HEAR`: the top-level `Reference`
folder vs the instrument folders; `Guide` and buses left alone). Playing runs
`set-playback`'s rule: with roll-on, or the entry's segue, the next song is
queued at the current one's end (where its last item ends), and the hand-over
is made on that frame: `Engine::render_into` renders through
`Performer::render`, which stops on the frame, loads the next song and plays it
from its start. The engine test renders three generated sessions and sees
song 1's last sample on frame 23,999 and song 2's first on 24,000.

## What a person still can't do with a setlist

- **Hear a hand-over on the sample through the sound card.** Offline it's
  exact; live, the next song is loaded when the control side next looks (the
  engine holds one project). Exact live needs the next song's graph made
  before the moment, beside the current one (two projects in the engine, or a
  preloaded second graph switched on the frame by the audio thread).
- **Transpose audio.** An entry's key moves the song's key, its chart and its
  items' pitch values; whether audio is heard pitched depends on the items'
  pitch being played (the pitch engine), which is the charting/key side's.
- Share a setlist with another organisation, seat a band, plan rehearsals, put
  a setlist on the calendar (see "not carried").
- See or edit any of it on a screen (screens weren't this task).
- Drive it by name from the CLI, MCP or HTTP: the actions table
  (`features/control/actions`) doesn't have these contracts yet; `WIRING.md`
  lists the lines to add.
- Open a setlist whose old file names songs only by session UUID: those UUIDs
  were in old session headers, which this library doesn't read, so those
  entries are `NotInLibrary` (shown by title) until the song's file gets that id.
