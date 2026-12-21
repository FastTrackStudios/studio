# `com.fasttrackstudio.timeline-notes.draft/2`: a CLAP extension for instruments that see the timeline

**Status:** draft, 2026-12-19. Its ids carry `.draft`, as CLAP's own drafts
do (owner, 2026-12-19); it is meant to be proposed to the CLAP project once
it has settled. Two versions: `.draft/1` and `.draft/2` (each note's typed
articulation). Both are implemented on both sides:
- **Host:** Session's CLAP host (`features/engine/plugin-hosting/clap-host`).
- **Plug-in:** Signal's CLAP (`apps/signal/clap`): Signal's sampler, its rig
  after it, and an editor.

**Proof:** the tests in [Proof](#proof).

**Files:**
- **C header:** `features/engine/plugin-hosting/clap-extensions/include/fts/timeline-notes.h`.
- **Rust, both sides:** `clap_extensions::timeline_notes`.

## The problem

A sampled legato transition is a recording of the bow change *into* a note.
Its new pitch arrives 100 to 330 ms after the sample starts. A sampler that
starts the transition at the note-on makes every legato note late.

Today a composer works around it in two ways:
- **A negative track delay:** one number for a whole track, wrong for most notes.
- **Per-velocity "legato delays":** the composer's sense of time bent to the library's.

Both exist because a CLAP instrument (or VST3, or AU) only sees each note
when it is due.

The sampler needs to see what is coming: the upcoming notes, articulations
and legato connections. Then it can:

- start each transition early by that transition's own lead, so the target
  note lands on the grid with no track delay;
- when playback starts in the middle of a transition, start in the middle
  of it, at the right point of the transition sample;
- do the same for every other time-dependent voice state: a release tail
  still ringing, a sustain mid-sample, the round-robin a note would have
  had.

## What it is

ARA, for notes. The host exposes the notes that will reach the plug-in's
note ports, ahead of time and over any range, in quarter notes and seconds.
It also exposes:
- the tempo map;
- the loop;
- the playback regions;
- a revision counter;
- change notifications naming the edited range.

The plug-in reads all of this on the main thread when told it changed. It
builds what it plays from it, off the audio thread, and its audio thread
plays its own lock-free copy against the CLAP transport. The plug-in never
calls the host from `process`.

The extension has two halves with one id, as CLAP's own `params` and `gui` do:

| struct | implemented by | called by |
|---|---|---|
| `fts_host_timeline_notes_t` | the host | the plug-in |
| `fts_plugin_timeline_notes_t` | the plug-in | the host |

### The host's half

| call | thread | what |
|---|---|---|
| `revision(host) -> u64` | any, lock-free | The timeline's revision. **0: there is none for this instance** (not on a track yet, or something before it can't be read ahead). It moves on every change of anything `read` can return. |
| `read(host, from, to, flags, out) -> bool` | main | The timeline between `from` and `to`, written to a `clap_ostream`. `from`/`to` are QN, or seconds with `FTS_TIMELINE_NOTES_RANGE_SECONDS`; `-INFINITY..INFINITY` reads everything. `false` when there is no timeline. |
| `set_playback_claimed(host, claimed) -> bool` | main | Claim, or give back, the timeline's playback (see [Two inputs](#two-inputs-two-versions)). `false`: the host can't stop sending the timeline's events. |

### The plug-in's half

| call | thread | what |
|---|---|---|
| `changed(plugin, revision, from_qn, to_qn)` | main | The timeline changed between `from_qn` and `to_qn`, now at `revision`. A tempo change reaches `INFINITY` from its point; a new timeline is `-INFINITY..INFINITY`. The host calls it after the change, holding no lock the plug-in's read would need, and never from inside `process`. |

ARA tells its plug-in about a change the same way
(`notifyContentChanged` with a content time range). A plug-in may treat the
range as a hint and re-read everything. Signal does: it re-annotates its
whole document, which is what keeps every start the same render.

## The stream

`read` writes a header, then five arrays:

1. notes
2. controllers
3. note expressions
4. tempo points
5. playback regions

Each array is sorted by time, and each element is `*_size` bytes as the
header says. Byte order is native: the stream never leaves the process.

| element | bytes | fields |
|---|---|---|
| header | 104 | magic `FTN1`, `header_size`, `revision`, the range read (`from_qn`, `to_qn`), `end_qn`, the loop (`loop_start_qn`, `loop_end_qn`), `flags` (`PROCESSED`, `LOOP_ACTIVE`), each array's count and element size |
| note | 48 | `start_qn`, `end_qn`, `start_seconds`, `end_seconds`, `note_id` (stable across edits, or −1), `port`, `channel`, `key`, `velocity`, `release_velocity` |
| controller | 24 | `qn`, `seconds`, `port`, `kind` (CC, pitch bend, channel pressure, poly pressure, program), `channel`, `number`, `value` |
| note expression | 32 | `qn`, `seconds`, `value`, `note_index` (into this read's notes), `expression_id` (`CLAP_NOTE_EXPRESSION_*`) |
| tempo point | 32 | `qn`, `seconds` (the host's own), `bpm`, time signature, `RAMP` (linear in QN to the next point) |
| region | 32 | `start_qn`, `end_qn`, `start_seconds`, `end_seconds` |

**What a range read holds:**

- **Notes:** every note sounding in the range (`start < to && end > from`),
  so a note that started before the range is there. It is what's sounding
  at the range's start.
- **Controllers:** those in the range, plus the latest value of every
  controller before it, at its own position, so the state at the start is
  known.
- **Note expressions:** those of the notes it holds.
- **Tempo map:** the whole map, always.
- **Regions:** those that overlap the range.

**Time.** QN 0 = second 0 = the CLAP transport's song position 0. Every
position has both bases, and the seconds are the host's, ramps integrated
by the host. A plug-in never has to agree with the host's tempo arithmetic.
Signal turns a ramp into 1/64-QN steps, each lasting exactly what the
host's seconds say, so every step boundary lands on the host's frame.

## What counts: after the host's MIDI processing

The timeline is **what the host would deliver to this plug-in's note
ports** as it plays. The host applies all of this before the timeline is
read:
- item positions, offsets, loops and mutes;
- overlapping items merged;
- its own deterministic MIDI processing: transpose, velocity curves,
  quantize, Cubase-style expression maps, REAPER-style input FX the host
  evaluates itself.

The header says so with `FTS_TIMELINE_NOTES_PROCESSED`.

If anything between the timeline and the plug-in can't be evaluated ahead,
the host offers no timeline for that instance (`revision` 0). That covers a
MIDI-effect plug-in in front of the instrument, or an arpeggiator running
live. The plug-in then plays the events it's sent, as any CLAP does. A
timeline the plug-in sees must never disagree with the events it would
have been sent.

## Articulations, keyswitches and note expressions

- **Articulations and keyswitches** travel as the MIDI that selects them:
  keyswitch notes are notes, CC58 (Cinematic Studio) and UACC's CC32 are
  controllers. The plug-in's own map decides what they mean, exactly as it
  would live. A host that maps articulations itself (an expression map)
  delivers the mapped MIDI, as it would to the plug-in's port. Because a
  range read carries the latest controller values from before its start, a
  read from the middle knows the articulation in force.
- **Note expressions** (`CLAP_NOTE_EXPRESSION_*`: tuning, vibrato,
  brightness…) travel with their note, by index.
- **MPE** is channels: per-note pitch bend and pressure are channel
  controllers on the note's channel.
- **Typed articulations (version 2, owner, 2026-12-19).** Each note may
  carry its articulation as a name (`staccato`, `legato`, `marcato`…, what
  the score says), beside the MIDI that selects it: an index into a table of
  names the stream carries once (64-byte UTF-8 records after the regions).
  Session gives the note's notation (an articulation mark on it). The MIDI
  still comes; a plug-in picks what it trusts.

**How Signal selects them** (`apps/signal/clap/src/articulation.rs`, before
it annotates): document mode reads the articulation controller (CC58, or a
patch's UACC selector) per channel, so:
- a **keyswitch note** (the patch's `keyswitch.notes`) becomes the
  controller value that selects the same articulation, at its place, and
  leaves the notes: a keyswitch never joins a legato line;
- a **typed articulation** becomes the controller value the patch selects
  that articulation by (found by id, label or alias) at the note's start,
  and the value in force before comes back before the line's next note
  (which may start before this one ends, legato). A name the patch can't
  select is left alone.

The controller is the patch's:
- **CC58** by the ranges of its `keyswitch.cc58_map`;
- **UACC** for a patch whose `selector` is `uacc`: the code on its selector
  CC (CC32 unless `selector_cc` says), each articulation's own `uacc` or the
  published table's. Nothing sent before a typed note means the patch's
  first long articulation, so that's the code that comes back (an unknown
  code selects nothing in UACC, so 0 wouldn't take the typed one back).

Proved: a keyswitch under a legato line leaves the line and selects
staccato at its place; a note typed staccato plays as a short and breaks the
legato line around it; for a UACC patch both are CC32 codes, and no CC58 is
sent (`apps/signal/clap/src/tests/articulation.rs`).

## Threads

| thread | may | must not |
|---|---|---|
| main | call `read` and `set_playback_claimed`, receive `changed` | block the audio thread |
| any | call `revision` | — |
| audio (`process`) | play the plug-in's own copy; read the CLAP transport | call the host, lock, allocate, wait for the main thread |

This is ARA's split. Signal's version:

1. On `changed`, Signal reads on the main thread.
2. A thread of its own annotates the read into a schedule (each event at
   its frame from the epoch, each transition prefired by its lead).
3. Signal publishes it as an `Arc`.
4. The audio thread adopts the new schedule at a block boundary.
5. A replaced schedule is freed by the annotator, never on the audio thread.

## Seeks, loops and discontinuities

The process call's `clap_event_transport` is the authority for *where* each
block is; the timeline says *what* is there.

**What the host must do:**
- **No straddling.** A host offering this extension starts a new process
  call at every discontinuity of the song position: a locate, a loop wrap,
  playback starting, a tempo change. A process call never straddles one,
  so its first frame is exactly its `song_pos_seconds`.
- **Playing flag.** `CLAP_TRANSPORT_IS_PLAYING` is set only while the song
  position advances with the audio.

**How the plug-in finds a discontinuity:** the call's song position isn't
where the last call ended, or `IS_PLAYING` turned on. That is a plain
comparison every CLAP plug-in can make. CLAP's event registry would allow
an explicit event, but a plug-in framework may not surface vendor events.
The rule above makes one unnecessary.

**What the plug-in must do (the determinism contract):** at a
discontinuity to position *P*, rebuild its voice state as a linear
play-through from the start of the song would have it at *P*. From that
call on, its output is the render from the start, **sample for sample**:
- a legato transition that began before *P* is mid-sample at *P*;
- a release tail is mid-ring;
- a round-robin is the one that note always gets.

Signal does it by replay:
- **What it replays:** it kills its voices, then replays its schedule from
  the start of the stretch of continuous activity that contains *P*,
  through its real render path, with the audio discarded.
- **Why replay:** it is the only way to be bit-exact. A closed-form "start
  at offset n with the envelope advanced" rounds differently.
- **Round robins:** they are a hash of the note's identity and a seed, never
  a counter, so any start picks the same samples.

**Render mode.** Replay costs time in the call where the discontinuity is.
The host says whether it has time to spend, with CLAP's own `render`
extension:
- **`CLAP_RENDER_OFFLINE`** (a bounce, a null test): no deadline. Every
  start is rebuilt in its call, exactly.
- **Realtime:** a short replay (up to 50 ms of audio) is rebuilt inline. A
  longer one goes to a worker thread, with the plug-in silent until the
  playhead reaches where it was built (150 ms on), then a 5 ms fade-in.
  From the end of that fade the output is exact again. A host pre-roll of
  150 ms hides the gap; Session makes one (below, "A seek while playing").
- **Realtime, from a stop:** no gap. A host keeps calling `process` while
  stopped, with the stopped playhead's position, so the plug-in knows where
  Play will start: the worker builds the start there while the transport
  waits (a cue, `DocumentPlayer::cued`). When the first playing block starts
  on that frame and the cue is ready, it's swapped in with no fade, and the
  output is the full render from its first frame, as offline. A start
  pressed before the cue is built (a few ms on the worker) comes in as a
  seek's does.

Session sets every CLAP to offline when its engine renders offline, in the
engine or in the plug-in's sandbox (`clap_host::Setup::offline`,
`sandboxed-plugin serve --offline`).

**Loops.** Nothing special: the host plays to `loop_end`, starts a new call
at `loop_start`, and the plug-in sees a discontinuity. Each pass is the
render from `loop_start`. The loop and the regions are in the stream so a
plug-in can prepare (warm samples, build a reconstruction ahead). They are
informational: the transport still decides.

- **Signal builds the wrap ahead.** In real time a loop's start can be a
  long replay. During each pass Signal's worker builds the voices at
  `loop_start` (a loop cue, `DocumentPlayer::set_loop`, from the process
  call's loop range), and the wrap swaps them in with no fade, as a cued
  start from a stop. Every pass is the render from the loop's start, sample
  for sample, even when the start is inside a slow transition
  (`every_pass_of_a_loop_is_the_full_render_from_its_start`).
- **Session tells the timeline at once.** A loop set or cleared through the
  transport reaches every instance's timeline (its revision moves) in the
  same action, not on the engine's next report
  (`a_loop_set_through_the_engine_reaches_the_timelines_at_once`).

**A seek while playing** (Session; owner's call pending, so a setting easy to
flip). The plug-in can't rebuild a long replay inline, so Session gives it
the time: the transport stops, lands at the new place, and plays from its
exact frame after the project's **seek pre-roll** (150 ms by default,
Signal's rebuild lead). The plug-in sees a seek while stopped, which it cues
(above), so the new place is heard exact from its first frame.
- **When:** playing in real time only (offline nothing waits), never while
  recording. While live input is heard (a track armed and monitoring) it's
  off by default, so someone playing along isn't left in silence by a jump.
- **The setting** is the project's (`ProjectState::seek_preroll`, saved with
  it, undone like any edit): Settings › Audio, "Seek pre-roll · this
  project", or `seek_preroll.set_for_playback on=false`,
  `seek_preroll.set_for_live_input on=true`, `seek_preroll.set_length ms=200`
  (up to 1000).

  ![Settings › Audio: the seek pre-roll](img/seek-preroll-settings.png)
- **Taken back** by a play (plays at once, from where it landed), a stop
  (stays stopped) or another seek (rolls again from there). A tempo, a loop
  or the click leave it rolling (`apps/studio/engine-assembly/src/tests/seek_preroll.rs`).

**Pre-roll and count-in.**
- A count-in or pre-roll that moves the song position is playback from the
  earlier position: everything between plays and is prefired.
- A count-in that freezes the position (a metronome only) must not set
  `IS_PLAYING`.

**Varispeed** (a transport rate ≠ 1) is outside version 1. A plug-in may
give its claim back while it lasts and play the events live.

## Look-ahead without latency

A plug-in playing from the timeline schedules each transition before its
note, by that transition's own lead, and **reports no latency**. Its
look-ahead comes from reading ahead, not from delaying. If it reported its
longest lead as latency, the host would delay every other track to match:
the very problem this removes.

## Two inputs, two versions

(Owner, 2026-12-19.) The sampler always tells apart:

| input | can see the future | plays |
|---|---|---|
| **Timeline playback**: the track's notes, read through this extension | yes | the **playback version**: the full patch, long legato transitions started early, look-ahead articulations, the note on the grid |
| **Live input**: a played keyboard; a record-armed, monitored track; a programmatic note | no | the **live version**: quick and zero-latency, with short transitions, faster attacks and no look-ahead |

**How the host marks them:**

- **The claim.** While the plug-in has claimed playback, the host sends
  none of the timeline's notes, controllers or expressions as `process()`
  events. Everything that arrives is live.
- **The flag.** Whether claimed or not, a host offering this extension sets
  CLAP's own `CLAP_EVENT_IS_LIVE` on every live event and never on a
  timeline event. The flag is CLAP core; this extension makes it
  normative.

**The rules that follow:**

- **Live input never arrives as timeline notes**, and monitoring a
  record-armed track counts as live.
- **A recorded take is timeline content when it plays back**, so a phrase
  played live comes back on the playback version: ultra-realistic.
- **A note started live while the timeline plays** (playing along over a
  track) takes the live version. The timeline's notes keep the playback
  version. Signal plays live input on a bank of its own, summed with the
  timeline's, so playing over a track never disturbs the track's exact
  playback.

### The live version in the patch (`LiveSpec`)

Every patch has a live version. A signalpack's library spec may describe it
patch-wide (`live { … }`) and per articulation (an articulation's own
`live { … }`, field by field over the patch's). Unset fields fall back to
the default:

| field | default | what |
|---|---|---|
| `transition_ms` | the patch's fastest low-latency zone (`legato_engine.low_latency`), else 40 | key → arrival of a live legato transition. The transition sample is entered this long before its measured arrival; the rest of its lead-in is skipped, and so is the amp envelope's attack (it runs on the recording's clock), so the arrival is as loud as the timeline's. |
| `legato_interval_max` | the patch's `live_legato_interval_max`, 2 | how far (semitones) a live note may be from its line's note and still join it legato; wider is a fresh attack |
| `transition_articulation` | the playback's | which legato set plays live (a library's fast or low-latency transitions) |
| `attack_trim_ms` | 0 | skipped off the front of a fresh attack, live |
| `latency_ms` | 0 | **read and kept, unused**: live latency is zero for now (owner, 2026-12-19) |
| `outgoing_fade_ms` | the playback's | the outgoing note's fade under a live transition |
| `destination_fade_ms` | the playback's | the destination's crossfade in under a live transition |

A patch that only defines playback gets the defaults (owner, 2026-12-19):
transitions that start at the key and speak as soon as the patch's fastest
low-latency transition does (40 ms with none), nothing delayed.

A live note joins its line legato only within `legato_interval_max`
semitones: short live transitions only sound right on small intervals, so a
wider leap is a fresh attack. It's set per patch and per articulation (a
solo violin's may be wider than a section's). The timeline has no such
gate: its leaps play their full transitions.

In Signal's engine the live version is the `live_profile` of
`SampleEngine`. With it off, live input plays the historical reactive path:
the velocity zone's wait (100 ms in the low-latency zone), then the
transition, arriving 133 ms after the key on the proof patch.

### Each instance's live setting

Each Signal instance keeps its own live setting, saved with the project
(the plug-in's `live-version` field), over the patch's `LiveSpec`:

| word | default | what |
|---|---|---|
| `on` / `off` | on | the live version, or the historical reactive path for live input |
| `transition N` | the patch's (`transition_ms`, per articulation) | key → arrival, 10–300 ms |
| `interval N` | the patch's (`legato_interval_max`, per articulation) | live legato within N semitones, 0–12 |

For example `on transition 90 interval 4`. A field it doesn't set falls back
to the patch's, articulation by articulation. It applies to live input
however it's played: on the live bank while the timeline plays, on the
document bank while stopped.

The editor's **Played live** section shows it and changes it
([drawn](img/signal-editor-live.png), [after two steps](img/signal-editor-live-stepped.png)):
- a pill turns the live version on or off;
- − and + step the transition by 10 ms and the interval by a semitone;
- a value set by the patch reads "(patch)"; a double-click on a value puts
  the patch's back.

**The live mark when not claimed.** A host that offers the extension but
refuses the claim still sends the track's notes as events, with the live
ones marked `CLAP_EVENT_IS_LIVE`. Signal reads the mark (nice-plug's
`ProcessContext::next_event_with_live`, FastTrackStudios/nice-plug #8).
While the document plays, it drops the unmarked events (the document already
plays them) and plays the marked ones on the live bank. Otherwise every event
plays. This sounds sample for sample as a host that handed over playback and
sent only the keys
(`a_host_that_marks_live_events_gets_the_keys_live_and_the_track_once`). A host that marks nothing (REAPER) gets the same: the
plug-in tells live notes from the track's by what the document plays at
their frame (`process_unclaimed`, `docs/specs/reaper-timeline-notes.md`).

## Versions

- The id carries the major version: `com.fasttrackstudio.timeline-notes.draft/1`
  and `.draft/2`. A plug-in asks for the newest id it knows first, then older
  ones; a host answers each id it implements (CLAP's own negotiation; its
  drafts do the same with `*_COMPAT` ids). `HostTimelineNotesClient::query`
  does it and says which it got (`version()`).
- **Version 2** keeps version 1's two function tables; its `read` writes the
  version 2 stream: magic `FTN2`, a header 8 bytes longer (the
  articulations' count and size), notes 8 bytes longer (an articulation index,
  `0xFFFF` for none), and the articulations' names after the regions. A
  version 1 reader that steps by the sizes reads a version 2 stream whole but
  the articulations (tested:
  `version_2_carries_each_notes_articulation_and_version_1_readers_step_over_it`).
- Within a version the function tables never change. A stream element may
  only grow at its end: every element's size is in the header, and a reader
  steps by it and reads the fields it knows. A controller kind a reader
  doesn't know is skipped.

**`host-timeline/1`** (the earlier extension, `docs/host-timeline.md` in
`clap-extensions`) is the same idea without ranges, seconds, expressions,
regions, the plug-in's `changed` or the live rule. Session still offers it,
so an older plug-in keeps working. Signal asks for `.draft/2`, then `.draft/1`.

## What a host without it gets

`get_extension` returns NULL. The plug-in is an ordinary CLAP instrument:
- everything it is sent plays live, on the live version;
- nothing is late by more than the live transition;
- nothing is delayed;
- its reported latency is 0.

For exact playback in a host without the extension, version 1 keeps two
options open (not built in Signal's CLAP yet):
1. **A MIDI file given to the plug-in:** the same document, built from the
   file's tempo map, played from the host's transport, kept in step with
   the project by hand.
2. **Latency as an opt-in** (`latency_ms`): the plug-in reports a latency
   as long as its longest lead and holds each live event back by that
   latency minus its own lead. Every note lands on time in any DAW, but
   the host delays the whole mix by that latency while monitoring.

## Compared with ARA and CLAP's drafts

| | ARA 2 | this extension |
|---|---|---|
| Content | audio sources, and the musical context (tempo, bar signatures, chords, keys); notes are what a plug-in *analysed* from audio | the MIDI notes, controllers and expressions the host will send, plus tempo, loop and regions |
| Direction | both: the host's model to the plug-in, the plug-in's analysis back | host → plug-in only |
| Reading | content readers per content type and time range | one `read` per range, one typed stream |
| Change | `notifyContentChanged` with a time range, inside edit cycles | `changed(revision, from, to)`, after the edit, plus a lock-free `revision` |
| Threads | model on the main thread; render never calls the host | the same |
| Playback regions | map source time to song time | the host maps; the plug-in sees song time only (simpler, enough for notes) |
| Scope | a framework of its own, beside the plug-in format | one CLAP extension, about 100 lines of header |

**Borrowed from CLAP's own conventions:**
- reverse-domain ids with a `/major` suffix;
- one id with a host half and a plug-in half (`clap.params`, `clap.gui`);
- `[main-thread]` and `[thread-safe]` annotations on every function;
- `clap_ostream` for data of unknown size (`clap.state`);
- sized, append-only structs;
- core features used where they already exist: `CLAP_EVENT_IS_LIVE`,
  `clap.render` for offline, note expressions for per-note data.

**Rejected:**
- **`clap.event-registry` for a "locate" event:** the position-continuity
  rule does the same job for any plug-in.
- **A shared-memory ring of upcoming events:** reading on the main thread
  and keeping its own copy is simpler and has no real-time contract to get
  wrong.

VST3 and AU have nothing like it. VST3's `ProcessContext` and the AU's
host callbacks describe only the current block. MIDI 2.0 has no look-ahead.
REAPER's per-item "MIDI chase" and negative track delays are the
workarounds this replaces.

## What a host needs to implement it

1. **Serve the timeline.** Per instance, the notes its note ports will get,
   after the host's own MIDI processing, as a sorted list with both time
   bases. Offer it as `fts_host_timeline_notes_t`, a range read over that
   list. `NotesTimeline::range` is the reference.
2. **Revision and notification.** A revision that moves on every change,
   and the plug-in's `changed` called on the main thread after each, with
   the changed range. `NotesTimeline::changed_range` is the reference.
3. **The claim.** While claimed, don't send the timeline's events. Mark
   every live event `CLAP_EVENT_IS_LIVE`.
4. **No straddling.** Start a new process call at every discontinuity.
5. **Offline mode.** Set `clap.render` to offline for bounces.

**Session (2026-12-19):**

| | status |
|---|---|
| range reads, both time bases, tempo with ramps | built (`clap-host` `fts.rs`, from the engine's `TrackTimeline`) |
| `changed` with the edited range | built |
| claim | built: the engine stops sending the track's notes to a claiming plug-in (`Mix::follow`) |
| `CLAP_EVENT_IS_LIVE` | built, claimed or not: a hosted CLAP that takes notes gets live input on an input of its own (`plugin_audio::LIVE`, wired by `project-graph` when `Makes::live_in` says so), marked live; the sandbox carries the mark to its child. Claimed, every note is live |
| a process call per transport run (wrap, locate, start, tempo change) | built (`clap-host` `audio.rs`; before this, one call per block straddled a wrap) |
| `clap.render` offline | built, in the engine and in the sandbox |
| the loop and regions in the stream | built: the transport's loop while it loops (handed over on the engine's report, every few seconds) and the song's regions (its marks) |
| note IDs | built: stable across an edit of the note (its item, its id in the item, the lap of a looped item, hashed) |
| note expressions | built: the item's per-note expressions, as CLAP's (volume, pan, tuning, vibrato, expression, brightness, pressure) |
| typed articulations (version 2) | built: the note's notation (its articulation mark) |
| timeline only after MIDI processing that can't be read ahead | Studio has no MIDI-effect plug-ins before an instrument yet; when it does, it must offer revision 0 there |

**Signal's CLAP (2026-12-19)** (`apps/signal/clap`):

| | status |
|---|---|
| the sampler from the timeline, live input on the live version | built |
| version 2's typed articulations and keyswitch notes, as the patch selects them | built |
| Signal's rig after the sampler (`signal::Patches` in a patch file's `rig`): its patches built off the audio thread; a program change on the timeline switches patch on its frame with Signal's 8 ms fade, a live one at once; a seek plays the patch switched to by then (the opening one before the first switch) | built |
| an editor: Signal on the family's frame (`app-frame`), the rig's patches (a click plays one), the timeline (the version the host offered, revision, notes, the claim), the instance's live setting, the playback version's schedule | built; opens and draws in Session on Linux (720×660, from the sandbox; the live setting [drawn](img/signal-editor-live.png), its + clicked twice and its double-click reset seen there), and the effect-tails toggle flips on a click ([drawn](img/signal-editor-linux.png), [after a click](img/signal-editor-linux-tails-off.png)). Two causes of the black window, both fixed: the softbuffer window waited for a resize that never comes (nice-plug #7), and the frame laid out zero pixels tall in a document with no height |
| effect tails at a start (a setting, on by default): at a seek the rig is rebuilt as a play-through would have it, its delays and reverbs ringing; offline replayed from the song's start (exact), live over Signal's tail length on a worker, crossfaded in 150 ms ahead | built |
| decoding what's played, not the whole patch | built: the timeline's notes (each with the articulation in force) when it's read; the keyboard for live playing when live input first comes; a soloed mic's zones only. Cinematic Studio Strings 1st Violins: 4.1 GB a track before, 1.4 GB played back now (3.3 GB more once played live) |
| the full Signal screen (`SignalLive`: macros, switches, the routing grid) in the editor | not yet: it needs the rig as a `LiveRig` and a `Profile` |

**What a plug-in needs to implement it:**
1. Answer `fts_plugin_timeline_notes_t`.
2. Read on the main thread at activation and on `changed`.
3. Build and swap off the audio thread.
4. Claim playback.
5. Follow the determinism contract at every discontinuity.
6. Play live input on its live version.
7. Report no latency for its look-ahead.

## Proof

The proof patch is synthetic and measurable (`test_plugins::legato`), built
as the test runs:
- **Transitions:** each sample is a quiet tone up to its measured arrival
  (250 ms), then one frame at −1.
- **Sustains:** each has one frame at +0.5 at its 20 ms arrival.
- **Zones:** every zone is rooted on its own note, so nothing is
  resampled; where a transition starts and arrives are frame readings off
  the audio.
- **Engine:** the patch's legato engine has CSS-shaped velocity zones,
  333 ms slow and 100 ms fast.

The phrase is one legato line: C, D (slow), E (fast), F (fast), at 120 bpm,
CC1 100.

**Session's engine, Signal's CLAP sandboxed as Session runs it**
(`apps/studio/engine-assembly/src/tests/signal_clap.rs`):

| | note at | transition starts | arrives |
|---|---|---|---|
| playback (timeline) | 1000 ms | −247.5 ms | **+0.0 ms** |
| | 2000 ms | −98.5 ms | **+0.0 ms** |
| | 3000 ms | −98.5 ms | **+0.0 ms** |
| live, on the virtual keyboard (live version) | key | +0.0 ms | **+40.0 ms** |
| live, historical reactive path (sampler test) | key | +1.4 ms | +133.0 ms |
| live, an instance saved with `on transition 90` | key | +0.0 ms | **+90.0 ms** |
| live, an instance saved with `off` | key | +1.4 ms | +133.0 ms |
| level: a live transition's arrival against the timeline's (sampler test) | | | **equal** (was half: the legato envelope's 80 ms attack ran from the 40 ms live entry) |
| played along: the keys an octave up, 250 ms behind each note, while the timeline plays | key | | **+40.0 ms**; the timeline's still **+0.0 ms** on its grid |
| played along in real time (the null device's clock, load ~23), `#[ignore]`d | key sent | +0.4 to +1.7 ms | **40.0 ms** after it starts; the timeline's **+0.0 ms** from its clicks (second pass: the first lost 32 blocks to the load) |

- **Latency:** Signal reports 0, in both modes.
- **Same bytes, any blocks** (what an instrument null test between Session
  and REAPER needs): an offline render through Signal's CLAP writes the same
  WAV file on two fresh engines and again on the same engine, and engines on
  64, 128, 512 and 1024-frame blocks render the same samples
  (`an_offline_render_through_signal_is_the_same_bytes_every_time_and_at_any_block_size`).
  The sampler alone renders a longer part (slow, fast and soft transitions,
  a leap, a rest, moving dynamics) to the same bits in blocks of 1 to 1024
  frames and irregular sizes (`sampler-bank` `tests::offline`). Both were
  seen to fail with clock-dependent noise added per block.
- **Mid-start null:** a render started inside the slow transition (875 ms),
  mid-sustain (1100 ms), inside a fast transition (1950 ms) and in the last
  release (4041.7 ms) differs from the render from the top by **exactly 0**
  over the overlap, and sounds from its first frame.
  - Seen to fail for the right reason: with the realtime seek policy forced
    on an offline render, the null inside the slow transition is off by
    7.1e-4.
- **Loop:** looping QN 3–5, the second and third passes equal the first
  exactly.

### Session against REAPER

Signal's half of the instrument null test: the proof phrase rendered by
Signal's CLAP in REAPER 7.86 (`-renderproject` in a REAPER of its own, the
dummy audio device, blocks of 64 and of 1024), nulled sample for sample
against Session. `scripts/signal-reaper-null/run.sh` does all of it; Session's
half is `reaper_null_session_half` (ignored).

| | frames identical | residual |
|---|---|---|
| REAPER, blocks of 64 against blocks of 1024 | 264000 of 264000 | none |
| REAPER against Session playing the same notes as events (the virtual keyboard, each on its frame) | 216000 of 216000, lag 0 | none |
| REAPER against Session's bounce from the timeline | 188640 of 216000, lag 0 | −0.9 dB: only around the three transitions |
| REAPER **with the timeline extension** against Session's bounce, blocks of 64 and of 1024 | 216000 of 216000, lag 0 | none |

Without [the REAPER extension](reaper-timeline-notes.md), REAPER doesn't
offer this interface, so Signal there plays every note as
live input: the **live version**, each transition starting at its note and
arriving 40 ms later. Session's bounce plays the **playback version**, each
transition prefired 98 to 247 ms so it arrives on the grid. They match
everywhere else, bit for bit. A REAPER render nulls against Session's only
once REAPER serves the timeline: [`reaper-timeline-notes.md`](reaper-timeline-notes.md)
is how. Until then the live version is what a host without it gets, and it
is identical in both.

Two things Signal did differently under REAPER, both fixed:
- **REAPER renders the moment it activates the plug-in, and activates it
  twice** (realtime, then offline). Signal loaded its patch on a thread per
  activation and played silence until one finished; the first load then put
  its player in place under the second, so each render lost different notes
  (blocks of 128 and 1024 were silent throughout). Now only the latest load's
  player plays, and an offline render waits for it.
- **A note whose sample wasn't decoded yet was dropped while it warmed**, so
  the first use of each sample file (the first note, the first transition)
  was silent. Offline, a missing sample is now decoded where the note needs
  it (`SampleEngine::set_decode_on_miss`, set by `DocumentPlayer::set_offline`).
  `an_offline_render_of_a_cold_patch_plays_every_note`: a cold patch renders
  the same bits as one decoded in advance; live, the first notes still drop.

**In Session's window.** A real library, Cinematic Studio Strings 1st
Violins, with its recorded legato transitions:
- **The phrase:** played by Signal's CLAP from the track's timeline (track
  3, rendered).
- **The same phrase live:** played on the virtual keyboard into an armed
  track (track 4).

Each render is normalized for the eye. The timeline's render flows through
each note on the beat. The live render's transitions start at each key and
swell in after it. The keyboard sends no CC1, so it is also a different
dynamic. Made by
`cargo run -p studio-engine --example timeline_notes_demo -- <folder> <patch>`
and opened in Session.

![Session: the phrase on Signal, its timeline render and its live render](img/clap-timeline-notes-session.png)

**A real library, a whole phrase** (Cinematic Studio Strings 1st Violins,
its recorded legato transitions; 14 notes, 12 s, slow and fast legato,
steps and leaps; `timeline_notes_demo`). With real samples the arrival is
read by pitch: the first 5 ms step where the pitch is within 40 cents of
the note's and stays there 30 ms (a 40 ms autocorrelation window, so a few
tens of ms of the figures are the tracker's own spread; the engine aligns
the library's measured arrival marker):

| note | grid | timeline: pitch arrives | live (keyboard): pitch arrives |
|---|---|---|---|
| E5 | 1.00 s | −30 ms | +260 ms |
| F♯5 | 1.50 s | +40 ms | +235 ms |
| G5 | 2.00 s | −30 ms | +215 ms |
| A5 | 3.00 s | +30 ms | +245 ms |
| B5 | 4.00 s | +40 ms | +250 ms |
| A5 | 4.50 s | +10 ms | (the same pitch already sounding) |
| F♯5 | 5.00 s | +55 ms | +350 ms |
| D5 | 6.00 s | −5 ms | +75 ms |
| E5 | 7.00 s | −35 ms | +205 ms |
| F♯5 | 7.50 s | +25 ms | +190 ms |
| E5 | 8.00 s | +25 ms | +145 ms |
| C♯5 | 9.00 s | +30 ms | +350 ms |
| D5 | 10.00 s | +20 ms | +170 ms |

From the timeline every pitch arrives within −35 to +55 ms of its line;
played live, 75 to 350 ms after the key (a leap wider than the live gate is
a fresh attack, whose sustain swells in). Listen:
`/run/media/Development/signal-timeline-proof/session-3/Media/timeline.wav`
and `…/live.wav` (each normalized to a 0.9 peak); the session itself opens
in Session.

![Session: the whole phrase on Signal, its timeline render and its live render](img/clap-timeline-notes-css-phrase.png)

The same measurements at the sampler's level, with no host
(`features/instruments/sampler/sampler-bank/src/tests/two_inputs.rs`), and
the extension across a real C ABI in both directions
(`clap-extensions/src/tests/timeline_notes_roundtrip.rs`).

Run them:

```sh
cargo test -p clap-extensions timeline_notes
cargo test -p sampler-bank two_inputs -- --nocapture
cargo test -p studio-engine --lib signal_clap -- --nocapture --test-threads 1
```

### In real time

Offline renders prove the plug-in's arithmetic; a real-time play proves the
path Session takes with a sound card: the engine on a real-time clock, the
plug-in in its sandbox with a 3 ms deadline, Signal's live seek policy. The
null output plays on its own clock and keeps a tape of what it played
(`null_device::NullDevice::with_tape`, `Config::tape_frames`). Signal plays
the phrase panned hard left; a click (a spike on every quarter note) plays
from an audio item panned hard right, so each arrival is read against the
timeline itself, whatever block a command landed in
(`apps/studio/engine-assembly/src/tests/signal_clap.rs`, `real_time`):

| Played in real time | Arrivals against their clicks |
|---|---|
| from the top | 3 of 3, +0.0 ms |
| stopped inside the slow transition, Play a third of a second later (cued) | 3 of 3, +0.0 ms, sound from the first frame |
| a seek while playing, 50 ms before QN 4's arrival, pre-rolled | QN 4's +0.0 ms (before the pre-roll it wasn't heard: inside the 150 ms the worker's build lands ahead of) |
| a loop QN 3 to 5, three passes | 3 of 3, +0.0 ms |
| a loop QN 4 to 6, its start on an arrival, three passes (the loop cue) | 3 of 3, +0.0 ms |

A block the sandbox answers after its 3 ms deadline passes through dry
(`Watch.late`), losing that block's sound whatever the plug-in did. So a
stretch that comes out wrong *with* blocks lost is played again (reported),
up to five times, then fails as "too busy to measure"; wrong with none lost
fails as wrong. The run above (2026-12-19, load ~20 on 32 threads beside
other builds): 2324 blocks, none missed, p50 0.31 ms, p99 2.1 ms, every
stretch right the first time.

Before the cue, the start from inside the slow transition lost that
transition in real time (the replay, 875 ms of audio, went to the worker,
150 ms ahead, and the arrival was 125 ms in). The blocks: 2028 played, p50
0.38 ms, p99 3.5 ms, one missed (the test runs at idle priority beside a
build).

```sh
cargo test -p studio-engine --lib real_time -- --ignored --nocapture
```

The same path in Session's window (`session --null`: the null output's
real-time clock), started stopped inside the phrase and played, Signal's
editor open on the timeline it claimed:

![Session playing in real time, Signal's editor open](img/signal-realtime-play.png)

## Effect tails at a start

(Owner, 2026-12-19: "delays and verbs would be nice so that they start inside
of that"; configurable, and can be turned off.) The sampler's voices are
rebuilt exactly at a seek; Signal's rig after it is too, when this is on:

- **How.** A replay worker (`apps/signal/clap/src/replay.rs`) holds a bank
  of the patch (sharing the samples) and a scheduler. Asked for the rig at a
  frame, it builds the rig fresh and plays the sampler's output through it
  up to that frame (the timeline's patch switches in place), its sound
  discarded, in the plug-in's own blocks and through the plug-in's own step
  (`Rig::play`).
- **Offline** (a bounce): replayed from the song's start, and waited for.
  A render that starts inside a delay's and a reverb's tails is the render
  from the top, sample for sample (through Session's engine:
  `a_start_inside_the_rigs_delay_and_reverb_hears_their_tails`).
- **Live:** replayed over Signal's tail length (`signal::TAIL_SECONDS`, 4 s)
  to a frame 150 ms ahead, then crossfaded in over 5 ms there; the audio
  thread only posts the request. A block that keeps time (a plate's
  modulation) then rings at another phase: the same tail at the same level
  (+0.01 dB over its first second), not the same samples.
- **The setting:** a patch file's `effect_tails on|off` (default on),
  overridden per instance by the plug-in's saved setting, which the editor's
  "Delays and reverbs ring on at a start" toggle writes. Off: nothing is
  replayed, as before (the rig rings on with whatever it held).

## Answered

By the owner, 2026-12-19 (1 to 5), and built since (6 to 8):

1. **The id** is a draft: `com.fasttrackstudio.timeline-notes.draft/N`, to be
   proposed to the CLAP project later.
2. **Live latency** is zero for now: `latency_ms` is read and kept, unused.
3. **Version 2** carries a typed articulation per note beside its MIDI:
   designed and built (above).
4. **The live transition** defaults to the patch's fastest low-latency zone,
   40 ms without one.
5. **Live legato leaps**: `legato_interval_max` is a live-version setting,
   per patch and per articulation, 2 semitones by default.

6. **The loop's latency** (was open question 1): a loop change reaches the
   timeline in the transport's own action, and Signal builds each wrap
   ahead ("Loops", above).
7. **UACC** (was open question 3): typed articulations and keyswitch notes
   select by the patch's UACC codes on its selector CC ("How Signal selects
   them", above).
8. **A seek while playing** (was open question 4; the watchdog's call,
   flagged to the owner): Session pre-rolls it by 150 ms, a project setting,
   on for playback and off while live input is heard ("A seek while
   playing", above).

## Open questions

1. **Live effect tails, exact.** Live, the rig is replayed over Signal's
   tail length only, so a block that keeps time (a plate's modulation) rings
   at another phase: the same level (+0.01 dB), not the same samples.
   Replaying from the song's start live too would make it exact, at the cost
   of the whole song's render on the worker at every seek.
