# The sync protocol, version 1

What the copies of one open song say to each other. The code is
[`session-link`](session-link/src/lib.rs): `frame.rs` has the bytes, `link.rs`
one copy's part, `door.rs` what whoever shares the session lets in. The carriers
(`features/session/carriers`) move whole messages and know nothing of this.

## What a carrier must do

- Take messages of at least 8 MiB (`carrier::SMALLEST_MAX_MESSAGE`) and refuse
  larger ones. A message arrives whole or not at all.
- Say who comes and who goes.

It needn't keep an order, nor deliver everything, nor only once. Every carrier
runs `carrier-conformance`.

## Frames

The first byte says which. All numbers are little-endian.

| Byte | Frame | After it | If it's lost, comes twice or late |
|---|---|---|---|
| 0 | `Update` | a Loro update | twice or late is harmless; lost, the next `Version` finds it |
| 1 | `Version` | a Loro version vector; empty: nothing | the next one does the job |
| 2 | `Session` | an author and session actions, JSON: who's here, presence, leaving | the next one replaces it |
| 3 | `Part` | message `u64`, index `u32`, count `u32`, whole length `u64`, bytes | the whole frame is as lost; the next `Version` finds it |
| 4 | tag | document `u64`, then a frame of kind 0, 1 or 7 | as that frame |
| 5 | `Document` | document `u64`: the one the session shows, from who shares it | said again at each heartbeat |
| 6 | `Refused` | document `u64`: changes to it weren't taken, for the sender holds another song | the sender is led to let go all the same |
| 7 | `Authors` | author `u64`s: whose first steps the sender's copy has | said again with each `Version` |

**Later versions.** A frame of a kind that isn't known, or that doesn't read, is
dropped and is no error. So a frame may be added without a new version, as 5, 6
and 7 were. A change to what a known byte means is a new version, and that is
told apart before the first frame, by the name a connection asks for:
`fts/session/document/1` (`iroh-carrier`), `fts/session/desk/1` and its
neighbours (`home-link`). A machine offers the names it knows; with none in
common there is no connection. JSON in kind 2 takes new fields and new actions
the same way: what doesn't read is dropped.

The version of what's *in* an update, the document's layout, isn't this
protocol's: see `loro-project` and `session-history` (`store::SCHEMA`).

## One rule for everything that goes wrong

Each copy says its `Version` when it arrives, when somebody else does, when its
line is there again, and at each heartbeat (two seconds at most). Whoever has
more answers with an `Update` of exactly what's missing. A lost message, an hour
away and a newcomer are the same case. An edit made with the line down is in the
copy, so there's no queue to keep.

- A newcomer's version is empty: the answer is the whole history, so any copy
  can carry the song on.
- Edits are sent as they're made, for they're to be seen elsewhere at once.
  What arrived since the last look is taken in as one batch.

## Parts

A frame larger than the carrier's largest message goes as at most 1024 parts,
each with a 25-byte header, in any order. Each sender numbers its own split
frames; the receiver keeps four unfinished ones of each sender and drops the
oldest beyond that. A part that comes twice counts once. Parts whose count or
length disagree make nothing.

## Which song

A document's number is a new one each time a song is opened. An update, a
version and authors carry it. A copy drops those of another number, and one that
doesn't know its number yet takes it from the first update.

Two songs must never be merged, whatever a frame claims. So whoever shares the
session looks at what comes from each copy (`door.rs`):

```
Unsaid ──says a version home has all of──────────────► It (its changes are taken)
   │  └──an update that begins nothing, or begins what its sender began──► It
   ├──a version with what home hasn't, nothing sent yet──► Another
   └──an update that begins somebody else's song─────────► Another
Another ──told `Refused`; still says so twice──► SentTo (shown a song nobody has)
SentTo ──speaks of that song──► Unsaid (told the real `Document`)
```

In `Another` and `SentTo` nothing of it is taken. The device keeps what it had in
a folder of its own, says so, and fetches the song afresh. That is the check of
lineage: a copy of a song written apart isn't merged side by side.

## Where it's tested

| Promise | Test |
|---|---|
| Copies agree after loss, repeats, delays, splits, absences | `project-document`, `tests/faults.rs` |
| Any document keeps `sync`'s promises | `sync-conformance` |
| Frames and parts survive the trip | `session-link`, `frame.rs`, `link.rs` |
| Songs too long for one message, from either side; two songs on one carrier | `apps/studio/src/tests/old_live_doc.rs` |
| A copy of another song is refused | `session-link`, `door.rs`; `project-document`, `tests/old_session_sync.rs`; `apps/studio/src/tests/another_song.rs` |
| Each carrier's, with many of the largest messages at once | `carrier-conformance` |
