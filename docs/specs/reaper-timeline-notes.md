# timeline-notes in REAPER

So that Signal (or any plug-in that reads `timeline-notes.draft`) plays its
**playback version** in REAPER as it does in Session: each transition
prefired so it arrives on the beat. Without it, REAPER sends a track's notes
as they play and Signal can only play the live version
([`clap-timeline-notes.md`](clap-timeline-notes.md), "Session against
REAPER").

## What REAPER allows

From REAPER's SDK (`reaper_plugin.h`):

- A hosted CLAP plug-in can ask its host for `"cockos.reaper_extension"`
  and gets REAPER's API (`reaper_plugin_info_t`, its `GetFunc`).
- Since REAPER 6.80 it can find where it is: `GetFunc("clap_get_reaper_context")`
  gives `void *(*)(const clap_host *host, int sel)`: `sel = 1` its track,
  `2` its take (item FX), `3` its project, `6` its index in the chain.
  Only the plug-in's `GetFunc` has it: an extension's returns NULL for it
  (REAPER 7.86, seen), so the extension gets it through the calling
  plug-in's host.
- An extension (a `reaper_*` library in `UserPlugins`) publishes a function
  to everything in REAPER with `Register("API_<name>", fn)`; anyone gets it
  with `GetFunc("<name>")`.

- REAPER marks no live input: notes from a record-armed, input-monitored
  track (the Virtual MIDI Keyboard, seen in 7.86) reach a CLAP plug-in
  without `CLAP_EVENT_IS_LIVE`, the same as the items' notes.

What it doesn't allow: an extension can't answer a hosted CLAP's own
`get_extension` query. REAPER's CLAP host answers only the extensions it
knows, so `com.fasttrackstudio.timeline-notes.draft/2` returns NULL there
whatever is installed.

## The route

The same interface, found another way.

1. **The extension** (`reaper_fts_timeline`, in `UserPlugins`) registers one
   function:

   ```c
   const fts_host_timeline_notes_t *FTS_TimelineNotesForClap(const clap_host_t *host, uint32_t version);
   ```

   It returns the same `fts_host_timeline_notes_t` table a host's
   `get_extension` returns for `.draft/{version}`, the same functions, called
   with the plug-in's own `clap_host`. Its lookup turns that `clap_host` into
   the plug-in's track with REAPER's `clap_get_reaper_context(host, 1)`, and
   its `read` builds the track's `NotesTimeline` through the REAPER API:
   - the track's MIDI items (position, length, mute), their active takes'
     notes and controllers, in project QN (`MIDI_GetProjQNFromPPQPos`) and
     seconds, clipped to each item;
   - the tempo map (`CountTempoTimeSigMarkers`, `GetTempoTimeSigMarker`);
   - the loop (`GetSet_LoopTimeRange`, when repeat is on).

   `revision` changes when the track's notes do. `set_playback_claimed`
   answers `false`: REAPER keeps sending the items' notes as events.
2. **The plug-in** asks its host for the timeline-notes ids, as now. If the
   host has none, it asks for `"cockos.reaper_extension"`, gets
   `FTS_TimelineNotesForClap` with `GetFunc`, and builds the same
   `HostTimelineNotesClient` from the table it returns
   (`HostTimelineNotesClient::query` does both). Everything after discovery
   is unchanged.
3. **Not claimed**, the plug-in plays the document, and tells the track's
   notes the host still sends from live ones by what the document plays:
   while it plays, a note-on with a document note of that key arriving at
   that frame, a note-off with one ending there, a controller the document
   sets there (each within 2 frames) is the track's and is dropped;
   anything else is live, and so is the note-off of a key held live, and
   so is whatever the host marks `CLAP_EVENT_IS_LIVE` (REAPER marks nothing).
   `DocumentPlayer::process_unclaimed`.
4. **Changes.** REAPER can't call the plug-in's `fts_plugin_timeline_notes_t`
   (an extension has no `clap_plugin`). The plug-in notices a new `revision`
   itself and reads again on its main thread.
5. **Offline.** REAPER renders the moment it activates the plug-in, so an
   offline render waits for the timeline's schedule as it waits for the
   patch.

## Rejected

- **Signal reading the project through the REAPER API itself:** the same
  REAPER calls, but in the plug-in, and only for Signal. The extension keeps
  the host half where it belongs, serves any plug-in that reads the
  interface, and leaves the plug-in's reader unchanged.
- **Sending the notes early (a negative track delay, or the plug-in
  reporting latency so REAPER compensates):** the plug-in would get each note
  early but by one fixed amount, not the lead each transition needs, and it
  would carry latency on every track; this extension's contract is latency
  0.
- **Muting the items while the plug-in plays the document:** it would edit
  the project. The unclaimed rule does the same without touching it.

## What's built

- **The extension:** `apps/signal/reaper-extension` (`signal-reaper-extension`),
  built as `libreaper_fts_timeline.so`; install it in REAPER's `UserPlugins`
  as `reaper_fts_timeline.so`.
  - Its read is pure (`read`): muted items, notes and controllers play
    nothing; a note plays from inside its item and stops at its end; the
    tempo map starts at QN 0 and carries a marker's unchanged time
    signature.
  - It never keeps a plug-in's `clap_host` past the plug-in's own call (a host
    goes with its plug-in, unannounced), so there is no timer: `revision` is
    an atomic, and a call on REAPER's main thread (the host's
    `clap.thread-check`) first reads the track again if the project's state
    count moved. `revision` moves only when what the track plays did.
  - A REAPER without a function it needs gets an extension that serves
    nothing but stays loaded: an extension answering anything but 1 is
    unloaded, and REAPER 7.86 then crashes on exit (seen).
  - A looped item (`B_LOOPSRC`) plays its source again every source length
    (its `GetMediaSourceLength` in QN, at the take's playrate), as far as
    the item reaches, a start offset's skipped events in the later passes.
    Checked in REAPER: the phrase looped to twice its length reads 8 notes,
    and the second pass arrives exactly one source length (216000 frames)
    after the first.
  - A plug-in on a take (item FX: `clap_get_reaper_context(host, 2)`) gets
    that take's item alone, the project's tempo map and loop with it;
    REAPER plays item FX on the project's timeline, so its schedule lines
    up as a track's does.
- **Signal:** finds it through `HostTimelineNotesClient::query`. Unclaimed,
  it asks its main thread every quarter second to check `revision`
  (`Task::CheckTimeline`), and an offline render waits until the timeline it
  read is scheduled.

## Proof

`scripts/signal-reaper-null/run.sh` renders the four-note phrase in a
REAPER 7.86 of its own (fresh resource folder, dummy device), at blocks of
64 and 1024, with and without the extension, and nulls each against
Session:

| REAPER render | against | frames identical |
|---|---|---|
| with the extension, blocks of 64 and of 1024 | Session's bounce from the timeline | 216000 of 216000, lag 0 |
| Signal as item FX, with the extension | Session's bounce from the timeline | 216000 of 216000, lag 0 |
| without it, blocks of 64 and of 1024 | Session playing the notes as events | 216000 of 216000, lag 0 |

And live keys over the timeline, in real time (`live.lua`, `live_check.py`):
REAPER plays the item on the dummy device while two keys an octave over the
phrase go into the armed, monitored track on the Virtual MIDI Keyboard, and
records the track's output. The timeline's three transitions land exactly a
beat apart, key 72 is heard, and the one live transition (72 to 74) arrives
where the keys put it. Before Signal told them apart, REAPER's unmarked keys
were dropped (seen: three arrivals, no attack).

With the extension, REAPER plays the playback version: each transition
prefired, arriving on the beat, as in Session. The script exits 1 unless
every row is exact and the live check passes.

Running REAPER from a script, learned the hard way:
- **`-newinst`, always.** Without it a second REAPER hands its project and
  script to one already running (`activating running instance`) and exits:
  it could have been the owner's.
- A script given on the command line from inside REAPER's resource folder,
  or from this repository's folder, silently doesn't run (7.86, seen); the
  runner puts it beside the scratch folder.
- Stopping a recording asks what to do with the take; the take is already
  on disk, so the runner ends that REAPER (its own) by its timeout.
