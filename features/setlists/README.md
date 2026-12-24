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
| `people/people` | contract | People (a name in a file), the seat vocabulary (Vocals, Guitar, Acoustic, Sax, FOH, Lights…; each seat's family is the team it's shown in: Vocals, Band, Tech), teams (rosters, and what each person may do in one), every people action, the `PeopleStore` service |
| `people/people-text` | library | A person's and a team's file as text: one format, read and written by both stores below |
| `people/people-files` | impl | `FolderPeople`: the people and teams in the setlists' folder |
| `people/people-fake` | fake | A people store in memory |
| `people/people-conformance` | conformance | What every people store promises |
| `people/people-account` | library | Where people meet the account: which person I am, a person's id in a session, an organisation's members proposed for a team |
| `events/event-report` | library | An event's views as data and printable text: show order, tech sheet, teams, one person's schedule |
| `songs/song` | contract | A song (id, title, artist, writers, CCLI, session folder and arrangements by relative path, key, tempo, length, tags, energy, colour, notes, its master rhythm chart and its part charts) and the library: put, remove |
| `sending/part-charts` | library | Which charts a musician gets for a set and in what key: the master rhythm chart, and their seats' part charts, transposed for their instrument |
| `setlists/setlist` | contract | Setlists (details, lineup, entries: songs with this set's key/arrangement/tempo, sections, items; notes, colour, stop or segue), events (show order, crew, recurring events), every setlist action; playing one (`Stage`, `PerformAction`); the `SetlistStore` and `SetPerformer` services |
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
parts (
    {seat bass, chart "Know Me - Bass.kf"}
    {seat sax, chart "Know Me - Alto.kf", written eb, instead true}
)
notes "Capo 2 for the acoustic.\nBreak after the bridge."
```

`chart` is the **master rhythm chart**: everyone gets it, in the set's key.
`parts` are optional charts for one seat of the lineup's vocabulary: whoever
plays that seat gets it as well (or, with `instead true`, instead), in their
instrument's transposition (`written`: `concert`, the default, `bb`, `eb` or
`f`). Which charts a musician gets for a set, and in what key, is
`sending/part-charts`.

A **setlist** is `<name>.setlist` anywhere under the setlists' folder. It names
songs by id (with the title as it was, shown when the song isn't here), never
by place, so it opens wherever the songs' folder is:

```text
// A setlist: Studio reads and writes it. Songs are named by their id.
version 2
id main_2026-12-06
name "Sunday Morning"
date 2026-12-06
starts 10:30
call 08:00
venue "Main Hall"
size 4
colour #3366ff
event main
notes "Communion Sunday"
entries (
    {id 1, section "Top Set"}
    {id 2, song know-me, title "Know Me", arrangement "Live", key D, transition segue, colour #ff0000, notes "Pad in from the welcome"}
    {id 3, song drive-to-la, title "Drive To LA"}
    {id 4, item break, title "Offering", length 300}
    {id 5, song sleeptalker, title "Sleeptalker", key F#m, tempo 128.5}
)
```

A song entry also holds what **this date** does with it (`SongPlan`), each
left out at its default, which asks for nothing (the song as its session
has it):

```text
{id 2, song know-me, title "Know Me", click false, guide false, tracks ("Keys" "BGVs"), rigs ({seat guitar, library user, preset "Chains/Lead"}), show busk, words none, capo 2, count-in 1, reference "https://…"}
```

- **What's heard** with the band: `click` and `guide` (`true`), `tracks`
  (`all`, `none`, or the stem groups that play).
- **`rigs`**: a seat's preset for this song, by library and the path in it.
- **`show`**: the lights (`song`, `generated`, `busk`, `none`); **`words`**:
  what's projected (`lyrics`, `lyrics-and-titles`, `none`).
- **`capo`** (a fret, to 11) and **`count-in`** (bars, to 8).
- **`reference`**: where to hear it. `add_reference_song` adds a song by its
  title and a link before the library has it: the entry shows the title, is
  `NotInLibrary`, and becomes the song once one is made from that title.

These are the plan. Nothing in the engine acts on them yet: `Followed` (the
song playing) carries them for whoever serves each (the click to in-ears
#1020, stems #1011, rigs #1016). `setlist::gaps` says what a set still needs:
an open seat, a song that isn't here, a seat with nothing to read on some of
its songs.

Events, people and teams are files there too (below).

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

## Events, lineups and people

An **event** is a dated occasion holding several setlists: a recital of
eight bands, a Sunday with a pre-service set and a main set. It is
`<name>.event` anywhere under the setlists' folder:

```text
// An event: Studio reads and writes it. Setlists are named by their id.
version 2
id spring-recital
name "Spring Recital"
date 2027-05-01
call 17:00
starts 18:30
ends 20:30
venue {id hall-b, name "Hall B"}
monitors ("IEM 1" "IEM 2" "IEM 3" "IEM 4" "AUX 1" "Drums" "Wedge")
tech "Spare DI at stage left"
crew (
    {seat foh, person tess-vale}
    {seat lights, person ollie-sand}
)
order (
    {starts 18:30, ends 19:00, items ({set band-1a} {item changeover, title "Switch over"} {set band-1b})}
    {starts 19:00, ends 19:30, items ({set band-2a} {item changeover, title "Switch over"} {open "Band 2b"})}
)
```

- **The show order** is a list of slots; each slot has a time range and,
  in order, setlists (`set`), sets still to come with no setlist (`open`:
  a slot can hold one band, or a placeholder filled in later) and items
  that aren't sets (`item`: a switch over, an intermission).
- **Links both ways.** A setlist in a show order says so (`event
  spring-recital` in its file); the event names it. `Setlists::apply`
  keeps the two true: placing a setlist moves it out of any other show
  order, dropping it unlinks it, deleting it takes it out, a copy isn't
  placed. A setlist made in an event gets a slot of its own at the end.
- **The venue** is named, not copied: the venue owns its rig and rooms
  (its folder, `hall-b`), and an event says which one with `venue {id
  hall-b, name "Hall B"}`, or only `venue "Hall B"` for a place Studio
  has no folder for. A setlist's own `venue` stays plain text. The
  event's `monitors` list stays on the event for now, until the venue
  has one.
- **The crew** (Tech for that night: FOH, monitors, lights, video, stage)
  is the event's lineup, with no songs.
- **Recurring events** replace series. `recurs (sunday)` makes an event
  recurring (it has no show order of its own). A one-set service (a weekly
  youth night) has setlists as its meetings, `<event>_<date>`, exactly as
  a series did. A night of several sets has occurrences that are events
  (`create_occurrence`: `<event>_<date>`, `of <event>`, with the recurring
  one's name, times, venue, notes, monitors and crew), each with its own
  show order. Old `.series` files are read as recurring events; the first
  change writes `<id>.event` and keeps the old text as `<id>.series.v0`.
  A setlist's `series` key (version 1) reads as `event`.

A setlist's **lineup** is who's on it: its band and vocalists.

```text
lineup (
    {seat vocals, person amy-north}
    {seat guitar, number 1, person jo-park}
    {seat guitar, number 2, person lee-cho, notes "DI 4"}
    {seat acoustic-guitar, person lee-cho, songs (2)}
    {seat keys, person gus-fair, then ({person kim-ode, at 3})}
    {seat bgv, person rae-lund, songs (1 3)}
)
players (
    {person lee-cho, monitor "IEM 3"}
    {person rae-lund, monitor "AUX 1", notes "Wedge"}
)
```

- A **position** is a seat of the vocabulary, numbered when a band has
  more than one (Guitar 1, Guitar 2: the number is the band's label for
  that line), with its own notes (input, DI).
- **One person, several positions**: Lee holds Guitar 2 and Acoustic; a
  position with `songs` is played on those songs only (acoustic on song
  2, BGV on songs 1 and 3, a lead vocal). Their **monitor** is theirs,
  once, in `players`; with the event's `monitors` list it must be one of
  those.
- **A seat changing hands mid-set**: a position's holders in running
  order; `then ({person kim-ode, at 3})` hands keys over at entry 3, and
  turns (A, B, A) are more holders. `at later` is a hand-over whose song
  isn't decided yet: shown to tech, and until it's set the one before keeps
  the seat. A song moved so that hand-overs would run backwards is refused;
  a song removed makes its hand-over `later` again.
- Teams follow the seats' families: Vocals (vocals, lead vocal, BGV,
  choir), Band (every instrument, direction) and Tech (the crew).

**People** are `People/<key>.person` (key, name, the seats they can do,
contact, colour, the account they sign in with, notes) and **teams** are
rosters, `Teams/<id>.team`, both in the setlists' folder. A lineup names
people by key; a person still in a lineup, a crew or a team can't be
removed.

```text
// A team: Studio reads and writes it. People are named by their key.
version 2
id tech
name "Tech crew"
org the-band
people ({person tess-vale, access owner} {person kim-ode, access planner} ollie-sand)
```

- **Access** is what someone may do in a team: `owner`, `planner`,
  `member` (said by naming them alone, so a roster from before access reads
  and is written as it was) or `guest`. It's in the team's file, so it
  works with no account. A team that has an owner never loses its last
  one, whichever action or store the change comes through. What each
  access allows isn't enforced anywhere yet (#1021).
- **With no account** a person is their key: `people-account`'s `person_id`
  is the same on every machine with the file, and signed out I'm whoever
  has the configured name. **Signed in** I'm whoever's file has my account;
  someone who only has my name is asked about, never assumed. Two people
  with one account (two machines' files that disagree) is a problem both
  stores report, and nobody is me until it's off one of them. A team may be
  an organisation (`org`): its members are proposed for the team, their
  access from their role (owner, admin → planner, member).
- **Two stores, the same files.** `SetlistStore` (`put_person`,
  `put_team`…) and `PeopleStore` (`PeopleAction`: one change at a time)
  read and write one format in one folder, by the same rules. The people's
  store can't see lineups, so it's handed what can: `Setlists::where_is`.

**Reports** (`event-report`, served as `read.get_event_report {event,
report}`; answers `{report, text}`): `show_order` (times, sets, who plays
what, songs with their song-only parts and hand-overs), `tech_sheet` (per
band: Name · Plays · Assignment · Notes, then each hand-over with both
monitors; the crew; open sets), `teams` (Tech, then each set's Vocals and
Band) and `schedule {person}` (one person's night: every set, what they
play, their monitor, their songs). The text prints; a screen draws the
data. From a folder: `cargo run -p setlist-files --example event_report --
<setlists folder> <event> tech-sheet`.

Why not "a setlist is the plan for one date" alone (#984's first answer):
a night with several bands is several plans (each band its lineup,
songs and rehearsals) that share a date, a crew and an order, so the
event holds them and each stays a setlist that plays as one today.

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
- **Not carried here:** rehearsals, the calendar,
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
- Share a setlist with another organisation, plan rehearsals, put
  a setlist on the calendar (see "not carried").
- See or edit any of it on a screen (screens weren't this task).
- Drive it by name from the CLI, MCP or HTTP: the actions table
  (`features/control/actions`) doesn't have these contracts yet; `WIRING.md`
  lists the lines to add.
- Open a setlist whose old file names songs only by session UUID: those UUIDs
  were in old session headers, which this library doesn't read, so those
  entries are `NotInLibrary` (shown by title) until the song's file gets that id.
