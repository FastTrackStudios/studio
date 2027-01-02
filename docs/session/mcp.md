# Session's MCP server: an agent mixing, editing and preparing songs

`session mcp` is Session's own MCP server: everything an agent needs to mix a
song and its drums, edit and comp, prepare a setlist and update a chart and
its lyrics, against the real song data. It is Studio's server
(`features/control/agents/studio-mcp`) with Session's profile
(`studio_mcp::SESSION`): Session's name and instructions, the multitrack tool
sets, and a prompt for each job below. It follows [`docs/ignition/mcp.md`](../ignition/mcp.md);
Session is one app of [the family](../apps.md).

## Register it

Claude Code, on a machine where Session is running:

```sh
claude mcp add session -- session mcp
```

| Machine | Command |
|---|---|
| Voyager (the installed app) | `claude mcp add session -- /Applications/Session.app/Contents/MacOS/session mcp` |
| battleship (a build) | `claude mcp add session -- /run/media/Development/<worktree>/target/debug/session mcp` (`cargo build -p session-app`) |
| No Session open (a library folder, on a copy) | `claude mcp add session -- session mcp --library <folder> --setlist <id>` |

- **Which app it attaches to.** The newest running *Session* for this user,
  found by its control socket's card (`app: "Session"`). A Studio or an
  Ignition running beside it on the same machine is never chosen; `--socket
  <path>` names one exactly. None running: it says which apps are, and
  `--start` starts a headless Session (left running for the next).
- **`--library <folder>`**: a headless Session of the server's own over a
  library (`<folder>/Songs`, `<folder>/Setlists`), on its own clock, stopped
  when the server ends. Work on a *copy* of the songs this way, never on the
  owner's live library: a song's saves and a setlist's edits are written.
- `--tools a,b` chooses the sets offered from the start; `--http
  127.0.0.1:<port>` serves streamable HTTP instead of stdio.

## What it offers

| Set | Holds | Offered at the start |
|---|---|---|
| `multitrack` | the set and the song read (`read_get_setlist`, `read_get_project`, `studio_use_song`), the song's notes (`song_notes_read`, `song_notes_write`), the comments on the mix (`review_*`, `review_read_*`), the transport, the faders (`mixer_set_volume`, `_pan`, `_mute`, `_solo`, `_trim`, `_polarity`, `routing_set_send_level`), mix snapshots, `listen_measure_mix`, `listen_compare`, `listen_listen`, `listen_align_mics`, history marks, undo, save | yes (56 tools, about 32,000 characters) |
| `drums` | a kit, or any parts edited together: set up, hits found, a preview, quantise, what is left to judge, settle or accept it, listen, export a copy (the `edit-drums` prompt; about 60,000 characters, where `edit` is 370,000) | no |
| `songs` | the library, a setlist's order, keys, arrangements, tempos, notes and transitions, performing it, a song's key change | no |
| `mix` | sends, routing, plug-ins and Signal chains on tracks (`effects_*`), presets, snapshots, variants, groups, vocal leveling | no |
| `edit`, `comp`, `midi`, `chart` | items, tempo, markers, computed edits, takes, lanes and comps, MIDI notes, the chart and its lyrics | no |
| `listen`, `transport`, `session`, `devices`, `window` | the rest of each | no |

`tools {sets: [...]}` adds sets. The start list is small on purpose: a client
holds it from the first message, and a test keeps it under 36,000 characters
(`session_starts_small_enough_for_a_client_and_offers_no_lighting`; Studio's
own `core,lighting` is far larger).

Never offered: the lighting sets (Ignition's), and the teams, events, lineups
and planning that moved to FastTrackStudio (`setlist_put_event`,
`setlist_put_team`, `setlist_publish_setlist`…). Not even `all` holds the
lighting lens (`lighting_*`). `run` still reaches any action of the table by
name, and `actions` searches them all.

**Read a song in parts.** `read_get_tracks` is its tracks, a line each, and
`read_get_items {tracks, from, to, limit}` a stretch of its items;
`read_get_score {item}` a MIDI item's score as MusicXML.
`read_get_project` is everything at once: 15 million characters for a song whose
18 drum mics are cut at 1,300 places. `edit_read_events` and `edit_read_judge`
take a `limit`, and a preview tells the 40 furthest moves unless `moves` asks
for more.

**The audio editor on screen.** `audio_editor_*` do what its keys and buttons do
(`audio_editor_next_place`, `audio_editor_accept_place`…) and
`audio_editor_view_*` set what it shows, in the window attached; with no audio
editor open they say so. They are in the `edit` set.

**Reading a song needs it open, or pointed at.** `studio_use_song {song:
"<title>"}` points every later call at that song, open or not; its tracks,
items, sends, fader and chain edits, snapshots and renders work on it as the
document is. What needs the live engine (`read_get_chart`, `read_get_chart_at`,
the `edit_read_*` reads, the transport) needs the song *open*:
`perform_open_setlist {setlist, from: <entry>}` opens the song at an entry (the first playable song without `from`), and `perform_next_song` moves on. `perform_go_to_song {entry}` is a window's: a headless `--library` server answers after a minute that no window took it in, so open at `from` instead. `{song: null}` points back at the open song.

Units: a volume is a gain (1 unchanged, 0.5 is -6 dB, at most 4), a trim is dB,
a pan is -1 to 1.

**Compare a proposed mix.** Call `listen_compare` (`listen.compare`) on
the open song. Both passes render from the beginning on a frozen copy,
with progress and cancellation through jobs. The transport, mixer, undo
history and revision stay where they were.

```json
{
  "span": {"from": {"bar": 17}, "to": {"bar": 25}},
  "change": [{"action": "mixer.set_volume", "id": 2, "gain": 0.5}],
  "source": {"hears": "point", "point": {"track": 2, "at": "post_fader"}}
}
```

Use seconds or one-based bars at either end, or a unique named
`{"marker":"In"}` or `{"section":"Bridge"}`. The left boundary uses a
section's start, the right its end. Omit the source for the master or use
`{"hears":"solo","tracks":[2,3]}` for a group through the master.
A change can set mixer and routing controls, and on a chain add, remove,
move, bypass or set an effect of ours. `listen_start_bounce` and
`listen_render_mix` take the same list, for the whole song at full quality
([`render.md`](render.md), "Trial changes").
Omit it to measure the original. Both passes are exact even with
`exact: false`. Limit a comparison to 14,400,000 frames (five minutes
at 48 kHz).

**The mastering section.** Effects on the chain `mastering` come after the
master, for the finished file. `mastering_hear_mastering {"mastering": true}`
plays the song through them, turned down to the mix's loudness and never up;
`mastering_swap_mastering` plays the other one. An export is the mix only unless it says
`"mastering": true`, and its report says which it was
([`render.md`](render.md), "The mastering section").

`before`, `after` and `delta` report the original levels. DC is the mean
on each channel. Clipped samples count both channels at or above full
scale. Silence spans are relative to the excerpt and cover at least
50 ms below −90 dBFS on both channels. `null_db` is the peak of the
sample difference in dBFS. `audible` flags a peak above −90 dBFS.

For auditioning, the louder pass is attenuated to match integrated LUFS
(RMS for short excerpts). A silent pass stays silent. `match_db` gives
both gains and `matched_null_db` gives the new difference. The inline
`waveform_png_base64` shows matched peaks before (blue, top) and after
(green, bottom). For up to ten seconds, `"inline":true` adds
`wav_base64.before` and `wav_base64.after` as mono 16 kHz PCM WAV.
The comparison writes no audio files.

**How a drum rings out.** Call `listen_listen_hits` (`listen.listen_hits`)
with the drum's folder as `sum`. The hits are the drum's by name, or seconds:

```json
{"sum": 12, "of": {"section": "Chorus"}}
{"sum": 12, "of": {"drum": "Tom 2"}, "change": [{"action": "effects.set_block_parameter", "…": "…"}]}
{"sum": 12, "hits": [31.2, 33.4], "others": [32.9], "window_ms": 6000}
```

`of` takes the drum the folder is named for unless told (`Kick`, `Snare`,
`Tom 2`, `Toms`), from what the drum edit found, where each stroke plays now,
else from the song's hit items and markers. `section` is every section of that
name; `range` is between two places, as in `listen_compare`
(`{"from": 31.2, "to": {"section": "Chorus 2"}}`).

- `fades` has one row a range: `whole`, `note` (half an octave each side of
  `note_hz`, the drum's lowest strong note), `body` (an octave above it to 2 kHz) and `attack`
  (2 to 12 kHz). `fade_20db_ms` is from its peak to 20 dB down. Where the next
  hit comes first it's null, and `falls_db` and `db_per_second` say how far and
  how fast it got.
- Each hit is followed for 2.5 s (`window_ms`, up to 8000) but never into the
  next one. `followed` counts those with room for it. The row is the middle
  hit's (the median).
- `soft` and `loud` are the same figures for the two groups of hits, when they
  are at least 4 dB apart.
- With `change`, the edits are tried on a copy, as `listen_compare` does, and
  the same hits are read again. `change.level_db` is how much louder the hits
  got; every other difference has that taken out. `change.after` is the whole
  second read.
- Each mic has its own `fades`. What other drums leak into a mic is part of
  what it hears, so read a fade that is longer in one mic than in the others
  with that in mind.

**What a sound goes through on its way to the master.** Call
`listen_trace_sound` (`listen.trace_sound`). It reads the song, renders
nothing and changes nothing:

```json
{"tracks": [14], "at": 62.5}
{"tracks": [14], "alone": true}
```

Read `findings` first ("Tom 1: 50 Hz to
63 Hz boosted by 3 EQs: EQ on Mic +6.0 dB, …").
Then `layers`: the sound asked about, and the other tracks that play the same
drum (by their names and folders; `alone` leaves them out). Each has its
`ways` to the master, its folders' first and then its sends':

- `gain_db`: every gain on the way added up, dB. `steps` has each: trim,
  automation before the effects, an EQ's output gain, a chain's gain, a send,
  and every fader with its pan, VCAs and automation as they are `at` that
  second of the song.
- `eq_db` (at `hz`, thirds of an octave): every EQ on the way added up, and in
  `steps` each EQ's own share.
- `stacks`: ranges two or more EQs move the same way by 1.5 dB or more, with
  each one's share.
- `left_out`: what has no one curve or gain: compressors, gates, dynamic bands,
  plug-ins, saturation, reverb, parallel layers. They're named, never guessed.

Mute is read and solo isn't: it's the way the mix is. In the window: a strip's
chain menu, **EQ and level to the master…**, which follows the song as it is
edited, and its automation second by second.

**Compare an export with the mix, or with another file.** Call
`listen_compare_sounds` (`listen.compare_sounds`) with the file as `b`; `a`
is the song unless given:

```json
{"b": {"file": {"path": "Renders/Song.wav"}}}
{"a": {"file": {"path": "Renders/Master 1.wav"}}, "b": {"file": {"path": "Renders/Master 2.wav"}}}
```

It finds where one lies in the other, to the sample, and holds them together
at the same loudness. Every change is from `a` to `b`. Read `findings` and
`warnings` first (with `"short": true` they come with each stretch's loudness,
true peak and punch alone, a tenth of the whole answer): they are in words ("Chorus: hits 4.5 dB flatter, mids 1.6 dB
up"). A warning is an export whose hits moved 3 dB or more, or a range of its
tone 2 dB or more. Then `whole` and each of the `sections`:

- `loudness` as each is (LUFS, dBTP), and `level_db`: how much a section was
  pushed forward or held back against the rest.
- `thirds_db` (at `thirds_hz`) and `ranges`: the change in tone, dB, each
  stretch at its own loudness.
- `punch_db`: how far the middle hit's peak stands above the level 400 ms
  around it, in dB, and how that changed. Negative is flatter. Hits are found
  by their attack, so a soft entry isn't one.
- `width` (side over mid), `correlation`, and `mono_db`: what's lost folded to
  mono, in LU.

`span` (seconds of the song) compares one stretch, quicker. With two files the
sections are the open song's, counted from `a`'s `from` (0 unless given); pass
`"sections": false` for files of another song. Two different recordings
(`same_recording` false) are compared overall only: tone, width and punch, and
never warned of. Files are mono or stereo, up to 30 minutes: WAV, AIFF, FLAC,
MP3, AAC or Ogg. A reference is for judging by. Nothing here changes the song,
and nothing makes a mix follow a reference's curve.

**While somebody listens.** `show_mode_start_listening` says that somebody
listens, here or on a phone. The app has the same switch: in the status list
(F8), under **More** on a phone, and beside the line on a web page connected to
the computer that plays. Whichever switched it, all of them show it, and a
phone that drops off leaves it on.
Only the owner ends a listening the owner switched on, in the app: an agent's
`show_mode_stop_listening` ends one an agent began, and is refused otherwise.
`read_get_show_mode` answers `listening` with since when, and `by_agent`.
Meanwhile:

- reading goes on, and everything a person does in the app, on a phone or in
  a browser;
- over MCP, the command line or the control socket, whatever changes the song
  or what plays is refused with `somebody_listens`: faders, mute and solo,
  play and stop too. What an agent may still do is save, end a history step
  begun before, and stop a render or bounce an agent started: the owner's
  exports wait undisturbed;
- a render or a bounce in the background waits at its next block, and goes on
  afterwards. A listen or measurement that answers when it's done waits for a
  minute at most and is then refused the same way: nothing was rendered;
- what waits or runs is in `jobs_list_jobs` and the status list, where the
  owner can stop any of it. An agent stops its bounce with `jobs_cancel_job`
  (`job` of the answer that started it) and its render with
  `listen_cancel_render` (`id`).

It ends with the app. Even with it off, a render made while the song plays
uses one thread and leaves the cores to the sound.

To leave the computer that plays alone, work on another: `studio_devices`
lists the owner's others, `studio_use_device` turns every tool to one, and
the song must be there too ([`../mcp/devices.md`](../mcp/devices.md)).

**Rendering.** `listen_start_render` starts a render in the background and
`listen_read_render` reads its progress and each file's numbers (peak,
clips, LUFS-M, LUFS-S, LUFS-I, LRA) as it goes: what the Render window
shows. `listen_start_bounce` makes a song's mix and stems, or every song of
a setlist, and `listen_read_bounce {within: 600}` waits for its end and
answers each file's loudness and true peak. [`render.md`](render.md).

**Albums.** Use `setlist_move_entry` to change order. Replace one entry’s
bounds and master settings with `setlist_set_entry_master`, for example
`{"setlist":"album","entry":1,"part":{"start":0,"end":145.5},"album":{"fade_out_ms":200,"gap_ms":750}}`.
Omitting `part` clears the bounds. Omitted album fields return to defaults.
Drive and ceiling use `drive_tenths_db` and `ceiling_tenths_db`.
Use `trim_tenths_db` from −960 to 0 for attenuation and either
`crossfade_ms` or `gap_ms` for the transition. The report includes
`stale` and each song's `reused`, `waveform` and optional `last_sound`
in seconds. A suggested boundary only takes effect through an explicit
entry edit.

Call `listen_album` with `{"command":{"op":"prepare","setlist":"album"}}`
and optionally a `reference` WAV path inside the command. Read with
`{"command":{"op":"read"}}` until `preparing` is false, then check `error`
and `measured`. During preparation, `progress` pairs entry IDs with percentages.
Finished entries can play immediately. `outdated` lists entries that require a
refresh. A ready sequence reports `duration` in seconds and `album` loudness.
The `cursor` gives the current entry, offset in seconds and playback state.
For continuous playback use
`{"command":{"op":"play","entry":1,"offset_s":0}}`. Add `"matched":true`
inside the command for A/B, using `"entry":null` for the reference.
Stop with `{"command":{"op":"stop"}}`.

## Track views

Use `command.recall_track_view` with a numeric `slot` in the open Session
window. Key bindings and controllers use the same action. Slots 1 through 6
recall Overview, Drums, Bass, Guitars, Keys and Vocals respectively. A missing
folder leaves the window alone. Saved views start at 7 in the order shown.

Saving or changing the list of views edits the song. Recalling one changes
only this window's visible tracks and folder folds. It keeps the mix, undo
history and other windows unchanged. The original hidden flags belong to
the mixer in the song. Choose **Show song defaults** to use those flags again.

## Comments on the mix

People listen to a mix on their phone and say what they hear where they hear
it. The comments are the song's own, in its document: every device that has
the song open has them at once, and they're saved with it.

| Call | What it does |
|---|---|
| `review_read_list_comments {done?, brief?}` | every open comment in song order: its `id`, `text`, who (`by`, `agent`), when, `at` and `until` (clock, seconds, bar, beat), `section` with its nth, the `track` it's about, what was `playing` there by folder, the `replies`; and `next` |
| `review_read_wait_for_comments {next, within}` | answers when somebody else says something: a new comment, a reply, changed words, one opened again (`new: true` marks them). `within` seconds, up to an hour; `timed_out` says nothing came. Without `next`: what nobody has answered, at once |
| `review_reply {to, text, done?}` | an answer under a comment; `done: true` ticks it off too |
| `review_comment {text, at, until?, track?}` | one of the agent's own. A place is `72.4`, `"1:12.4"`, `{bar, beat?}` or `{section, nth?, bar?}`; a section alone as `until` is its end |
| `review_mark_done {id, done?}`, `review_rewrite {id, text}`, `review_take_away {id}` | tick off or open again (anyone's); change or remove its own |

What an agent writes shows under its own name: `name` in the call, else
`FTS_AGENT_NAME`, else what the MCP client calls itself (`claude-code` is
"Claude Code"). It is no step of the undo of the person whose window it works
in, and nobody's undo takes away what somebody else said.

From a shell: `session do review_read.wait_for_comments within=600`, `session
do review.reply to=c7f3k9x2m text="Voice down 1.5 dB" name=Mixer`.
`comments.*` are the document's own actions the pages use; an agent uses
`review.*`.

## Keep something with the song

An agent's or a script's own notes, by section (your script's name) and key,
on the song or on one of its tracks. They're saved, shared and undone with the
song, and an old Studio session brings the ones it had.

| Do | Call |
|---|---|
| Keep a value | `script_state_set_script_state {section, key, value, track?}` |
| Forget it | `script_state_remove_script_state {section, key, track?}` |
| Read them | `read_get_project`, under `script_state` |

A name is at most 256 bytes and a value 65,536: a file goes in the song's
folder and its name here. A track that's removed takes its own along.

## The workflow

1. **Read the set.** `read_get_setlist {setlist}`: its entries (song, title, key,
   transition) and, per song, whether it is here, its length and key.
2. **Read the song.** `read_get_tracks`, then `read_get_items` for a stretch;
   `read_get_project` for the rest: `tracks` (id, name, parent, gain, pan,
   trim, polarity), `sends`, `items`, `marks` (markers and sections), `tempo`,
   `snapshots`, `compings`, `mix_variants`. It is large: read a part at a time.
3. **A way back.** `mix_snapshot_take_snapshot {id, name}` keeps faders, pans,
   sends and plug-in state; `project_history_mark_history {name}` marks the
   document (items, edits).
4. **Change it and measure.** `listen_measure_mix {span, tracks}` renders the
   span through the mix: per track and the master, loudness (integrated,
   short term, true peak), crest, spectrum. `listen_listen` measures a point of
   a chain.
   A track added with a name its folder already has is numbered
   (`Drum samples 2`), and the answer says so (`{id, name}`; a batch's
   doesn't). Look for the first before adding one.
5. **Save.** `project_file_save_session` writes the song; `history_undo` takes a
   step back; `mix_snapshot_recall_snapshot` puts a mix back.

## Workflows: a job done step by step, each step checked

A workflow is a folder of `workflows/`: its steps, the read that says each is
done, its guide, and a proof that does the whole job on a made-up song. From
that folder come the MCP prompt of its name, `workflow export` and its page in
[`docs/workflows`](../workflows/). The tools are the `workflow` set:

| Tool | What it does |
|---|---|
| `workflow_list`, `workflow_get` | the workflows, with what each is told and what it waits on if it can't be begun; the runs of this song |
| `workflow_begin {name, args}` | a run, kept in the song's folder (`workflows/<run>.json`), with a history mark from before it |
| `workflow_step_done {run, step}` | reads the step's checks now. One that doesn't hold refuses it, with what was read and what must be there. Otherwise a mark, and the next step with its guide |
| `workflow_status {run}` | where a run is; another agent can go on from it |
| `workflow_abandon {run, restore}` | given up; `restore` puts the song back to how it was before, as one undo step |

A step with nothing to do in this song is left out with the reason
(`leave_out`), which the run keeps. The window shows the run and its step with
the song's steps, and ends it or puts the song back.

`session workflow list` names them; `session workflow export mix-a-kit --to
~/.claude/skills` writes one as a skill (`mix-a-kit/SKILL.md`).

| Workflow | Offered by |
|---|---|
| `mix-a-kit`, `comp-takes` | Session, Studio |
| `lighting-from-chart` | Ignition, Studio |
| `chart-from-recording` | listed, can't be begun yet: `workflow_get` says what it waits on |

To add one: a folder with `workflow.json`, `guide.md` (a `## <step>` for each
step) and `proof.luau`, its line in `features/control/workflows/workflows/src/shipped.rs`,
a proof in `apps/studio/src/tests/workflows.rs`, and `UPDATE_WORKFLOWS=1 cargo
test -p workflows` for its page.

## The jobs (each a prompt)

| Prompt | The calls, in order |
|---|---|
| `mix-a-song {song, brief}` | which tool answers which question, the steps that come back (both below), then `studio_use_song` → `mix_snapshot_take_snapshot` → `mix_check_check_mix` → **gain stage** `listen_measure_mix`, `mixer_set_volume` / `mixer_set_trim` → **balance** `mixer_set_volume`, `_pan`, `_mute`, `_solo`, `routing_set_send_level` → **tone** `effects_add_block`, `plugin_query_describe_effect`, `effect_settings_set_effect_settings`, each tried with `listen_compare` → `mix_snapshot_compare_snapshot` / `recall` → `project_file_save_session` → `project_file_check_saved_session` |
| `master-a-song {song, brief}` | `effects_read_get_chain {owner: "mastering"}`, and `"master"` for an older song's → the chain as a list of edits → `listen_start_bounce {versions, matched: true}`: the plain mix, and the master with `mastering: true`, each again at one loudness to choose by → `listen_read_bounce {within}` → `listen_compare_sounds {short: true}` of the two → only then handed over |
| `answer-comments {song}` | `review_read_list_comments` → `mix_snapshot_take_snapshot` → for each: `listen_measure_mix` over its range, the change, `listen_measure_mix` again → `review_reply` → `project_file_save_session` → `review_read_wait_for_comments` |
| `mix-drums {song, bus}` | the `drum-mixing` skill (`~/.claude/skills/drum-mixing`) is the workflow: open the song, snapshot → polarity and alignment (`listen_align_mics` on the times the hits play now, its answer in the track's `align` block; never `item_slip_item` on an edited kit) → leveling (`editing_add_edit_group`, `edit_mark_kinds`, `edit_detect`, `edit_level`, `edit_read_events`) → the -23 LUFS lock (`listen_measure_mix`, `mixer_set_volume` on the folder) → balance → gates (`effects_*`, `effects_set_block_key`) → tone |
| `edit-drums {song, feel}` | open the song → `edit_set_up_kit` → `edit_detect`, `editing_set_detect_settings` per drum → `edit_read_judge` (timing before) → `edit_read_preview` (what it would do, nothing changed) → `edit_quantize_events` (all mics cut alike, one undo step) → `edit_read_judge` (timing after, the places to listen to, worst first), `edit_place`, `edit_fix`, `editing_mark_events` → `project_file_save_session` or `project_export_export_project` |
| `edit-and-comp {song, change}` | `read_get_project` → `project_history_mark_history` → `item_split_item`, `item_move_item`, `item_slip_item`, `item_set_fades`, `edit_*` → `takes_explode_takes`, `comping_add_lane`, `comping_create_comp`, `comping_comp_whole_lane`, `comp_analysis_*` → `history_undo` / `project_history_restore_history` → save |
| `tune-a-vocal {song, track, brief}` | `tuner_analyse_takes {items}` → `tuning_read_list_tuned_notes`, `tuning_read_propose_tuning {id, snap}` → `tuning_snap_tuned_notes` (the doubtful notes stay), `tuning_set_tuned_pitch`, `_drift`, `_vibrato` → `tuning_read_measure_tuning` → `tuning_bypass_tuning`, `tuner_render_tuned_take` → save. [`tuning.md`](tuning.md) |
| `prep-a-setlist {setlist, brief}` | `read_get_setlist`, `read_get_setlist_problems` → `setlist_add_entry`, `_move_entry`, `_remove_entry` → `setlist_set_entry_key` (a `{root, minor, sharps}`), `_arrangement`, `_notes`, `_transition` (`segue` / `stop`) → per song the guide (`read_get_project`: Guide, Click and Cues tracks, `tempo`, `marks`; `transport_set_metronome`) → `perform_open_setlist` |
| `update-chart-and-lyrics {song, setlist, change}` | open the song (`perform_open_setlist {from}`) → `read_get_chart`, `read_get_chart_at` → `chart_set_lyric {bar, words}`, `chart_name_section {section, name}` (from 1), `chart_set_key`, `chart_set_chord`…, or the whole Keyflow text `chart_set_chart_text` / `song_chart_set_chart` → `history_undo` → save |

### Which tool answers which question

| Question | Call |
|---|---|
| Is anything silent, doubled, left over or wrongly routed? | `mix_check_check_mix {listen}` |
| Did that change help, or would it? | `listen_compare {span, change, short: true}`: on a copy, at the same loudness, in words first |
| What does this drum sound like, and how long does it ring? | `listen_listen_hits {sum, of}`, with `change` for before and after |
| Where in the chain does it go wrong? | `listen_listen {points, span}`, every point in one call |
| Why is it so loud, or so bright? | `listen_trace_sound {tracks, at}`: every gain and EQ on its way, added up |
| How loud are these tracks, and the mix? | `listen_measure_mix {span, tracks}` |
| How does it compare with the reference, the last export, the master? | `listen_compare_sounds {a, b, short: true}` |
| Can a person hear it? | `listen_render_points {points, span, master}`; ten seconds: `listen_compare {inline: true}` |

Steps that come back, without a script:

- **A folder's effects, only what matters:** `read_get_tracks`,
  `effects_read_list_chains`, then `plugin_query_list_effect_parameters {slot,
  changed: true}` for each block: what isn't at its default.
- **A few tracks over a section:** `listen_compare` with `source: {hears:
  "solo", tracks}` and no `change`. Its `span` takes sections by name; the
  other listens take seconds.
- **One change, one undo:** `batch {label, calls: [{name, args}]}`: all of them
  or, when one is refused, none. An `{action, …}` of a `change` is `{name:
  action, args: {…}}` there.
- **Save and check:** `project_file_save_session`, `project_file_read_get_song_file`
  for the path, `project_file_check_saved_session {path}`.

What mixes have taught is in the `session-mixing` and `drum-mixing` skills, not
here.

### Mix-prep, step by step (as run on an album, 2026-12-24)

What brought a tracked song to a balanced start, in this order:

1. `media_finding_find_missing {dry_run: true}`: nothing silent. Files moved:
   again with a `folder`.
2. `mix_snapshot_take_snapshot`. Buses: `routing_add_send` to the bus, then
   `routing_set_parent_send {track, on: false}`, or the track is heard twice.
3. Trims before effects. `listen_measure_mix {tracks, span, post_fader: false,
   master: false}` for each mic's true peak; `mixer_set_trim` brings each to
   −6 dBTP, so one compressor threshold suits every song. A tom played seldom
   has only bleed to measure: 12 dB or more under the others says so.
4. Our effects: `effects_add_block {owner: {track}, layer: "Main", block: {id,
   name, kind: {signal: "eq"}}}` (`id` a decimal number of your own, in
   quotes), then `effect_settings_set_effect_settings {slot, settings: {type_1:
   "low shelf", gain_1: -3, q_1: 0.7}}`: several at once, as one undo step, in
   the units the window shows. A name or a value the effect hasn't is refused
   with what it has.
5. Balance by measuring over the choruses, twice: kick −25.5 LUFS, snare −27,
   cymbals and rooms −34, bass −23.5, rhythm guitars −19.5, lead vocal −20.7;
   the kit −23 over the song, then left alone.
6. The vocal ridden: `automation_automate {address: {holder: {track},
   parameter: "trim_volume"}, new_id}` and `automation_write_points {id,
   points: [{at, value}]}` (`value` a gain, not dB), so its fader stays free.
7. `listen_start_render`, `listen_read_render`; the mix bus down until the
   true peak is −6 dBTP.

A comped track imported from REAPER plays the lane its comp was rendered to
(`compings[].comping.active` is a lane): a comp edited there isn't heard until
`comping_set_active_comp`. Where the comp has no area, that is silence, so
first give it the lane there: `comping_add_comp_area` with the lane that plays.

Reach for `batch` when there are many: it is one undo step, and the engine
takes it in once.

### Align a kit

Select tracks or their folder and choose Edit → Align microphones (Ctrl+Alt+J).
The eight seconds begin at the time selection or edit cursor. Select a row,
then Use focused mic to change the reference. Up and Down move focus, Left and
Right nudge one sample, F flips polarity and U includes or excludes a row.
A and B audition the dry mono sum at matched integrated loudness. Pair A and
Pair B isolate Kick In/Out or Snare Top/Bottom when either is focused.
Other microphones play with their reference. Stop ends the audition.
Apply selected writes track effects together. Undo takes the whole change back.

The open song's `mix.align_tracks` accepts `{"tracks":[42],"from":48}` for
a folder or a list of tracks. Add `"reference":62` to override the overhead.
The result gives the current and proposed signed delay in 48 kHz samples
(positive means later), polarity, correlation and whether each mic is included.
The `pairs` array gives each close pair’s correlation and summed
20–120 Hz RMS in dBFS across the audition, before and after the checked
changes. A weak match on either mic, a drop in pair correlation or a loss
of low end leaves both out by default. Review the proposed changes first. Add `"apply":true` to commit, optionally
with `"fixes":{"44":{"samples":15,"flip":false},"45":null}` to set one
correction and exclude another. A linked trigger follows its mic's timing.
Rooms and overheads retain their distance by default. Check match means
the score was weak, a different cycle matched just as well or the search
reached the edge of its 8 ms range.

### Check a mix on the monitor pair

Click MON in the transport. Ctrl+Alt+M checks mono, Ctrl+Alt+D dims
and Ctrl+Alt+X cuts outputs 1–2. Set the dim amount in Audio settings.
Mono sums L+R and Difference sums L−R at −3.01 dB per channel.
Left and Right play one side in both speakers. The monitor level follows
the master and auditions, with a 5 ms ramp. Set reference stores the
current level for these speakers. Ref recalls it. Calibrate against an
external meter for your room. Double-click the level for unity. Alt+double-click to type dB.

In the MCP `devices` set, `audio_output_set_monitor` accepts any subset of
`{"mode":"stereo","cut":false,"dim":false,"dim_db":-20,"level_db":0,"reference_db":-18}`.
For keys and surface buttons use `audio_output.toggle_monitor control=mono`.
Other controls are `difference`, `left`, `right`, `cut`, `dim`, `reference`,
`quieter` and `louder`. For a button already assigned, first send `control_surface_unmap_control`
`{"surface":"desk","control":"mute1"}`. Then send `control_surface_map_control`
`{"surface":"desk","mapping":{"control":"mute1","target":{"does":"run","call":{"action":"audio_output.toggle_monitor","control":"dim"}}}}`
to reassign a desk button. The device keeps these preferences.

In the `mix` set, call `mixer_set_solo_mode` with `{"mode":"pfl"}` or
`{"mode":"afl"}`, then solo tracks normally. PFL listens after inserts,
before the fader. AFL includes fader and pan. Both leave the master and
exports alone. The song keeps its solo mode. Use `in_place` to restore
ordinary solo.

### The drum-mixing skill's old tool names

The skill was written against old Studio's MCP; each name is a Session tool now
(the same table is `PARITY` in `studio-mcp`):

| Old | Session |
|---|---|
| `session_open` | `project_file_open_session` (or `perform_open_setlist`) |
| `mix_state`, `session_tree` | `read_get_project`, `effects_read_list_chains` |
| `track_set` | `mixer_set_volume`, `_pan`, `_mute`, `_solo`, `track_rename_track` |
| `mix_snapshot` / `mix_restore` / `mix_diff` | `mix_snapshot_take_snapshot` / `_recall_snapshot` / `mix_read_compare_mixes` |
| `listen_align` | `listen_align_mics` |
| `mix_measure`, `listen`, `listen_hits` | `listen_measure_mix`, `listen_listen`, `listen_listen_hits` |
| `drums_level` | `editing_add_edit_group` + `edit_level` |
| `drums_fundamental`, `hits_list`, `hits_mark` | `edit_read_fundamental`, `edit_read_events`, `edit_mark_kinds` |
| `signal_block_set`, `fx_set` | `effect_settings_set_effect_settings`, `effects_set_block_parameter`, `effects_bypass_block` |
| `signal_run` | `effects_add_block`, `effects_replace_chain` |
| `block_measure` | `effects_read_get_block_analysis` |
| (none: files found by hand) | `media_finding_find_missing {folder?, dry_run?}`: a song's files that aren't where it says, looked for by name beside it, and played from where they are |
| `MIX_VARIANTS_*` | `mix_variants_*` |
| `SESSION_HISTORY_RESTORE` | `project_history_restore_history` |
| `listen_ab` | not carried (`listen_render_mix` twice and `mix_read_compare_mixes`) |

## Window status

Call `studio.windows` on a running Session. Each window includes `status`
even when the bottom list is closed. Check `notices.urgent` first. The
other notices, `missing_media`, `effects_off`, `not_imported`, `unwritten`,
`save_error`, `refused`, `message` and `overload` describe that window’s
song. `device.text` is the quiet readout on wide windows.

`status.jobs` runs oldest to newest. A total of zero means the length is
unknown. The waveform batch counts files. The current file can have its
own job. Send `jobs.cancel_job` with the job’s `id` only when `cancellable`
is true. A cancelled job stays listed until its worker stops.

Click the bottom bar or press **F8** to see the list. **Escape** closes
it. A new write fault opens the list once. Closing it leaves the warning
available until writing succeeds. Live mode hides routine activity.

## What a song came back with

A song closed with changes that weren't saved comes back with them.
`project_file.get_song_file` says so in `came_back`: `unsaved` is when the last
of them was made, `outside` when something else last wrote the file, and with
both the person is asked which one they want (`before` is the step with the
song as it was here, `file_kept_as` the version the file was kept as).
`project_history.restore_history` goes back, and undo takes it back again:
`{"to": "saved_file"}` to the file as it is on disk, `{"to": {"step":
{"revision": 12}}}` to a step, `{"to": {"version": {"name": "…"}}}` to a
version the file keeps, the version open staying the one open. Saving keeps
everything as it is.

`waiting` in it means the file was written over by another program while the
song is open, and nothing of it is in the song yet: `differences` lists what it
has otherwise, `file_kept_as` is the version it was kept as. In the window,
saving asks the person first. A save from a script takes both together, and
says so in `came_back` afterwards.

## One step taken back, the rest kept

`history.undo` steps back through one person's own edits. To take back one
step from further down, by anyone, read the song's steps and revert it:

1. `read.list_steps {"limit": 20}`: newest first, each with its `step` (its
   identity, as text), `label`, `when` and whether it's `yours`.
2. `revert.revert_step {"step": "…"}`: everything done since stays. It is a new
   step for everybody in the song, and undo takes it back.

It is refused as `ChangedSince` when part of the step was changed again later.
Nothing is changed by the refusal. `"keep_later": true` reverts the rest and
leaves what was changed again as it is now. A step that made something later
work stands on (a track with a take on it since) is refused as `StepInUse`.

Members can do it, guests can't. In the window: **Steps**, then **Everyone**,
then **Revert** on the line. Its command is **Open steps**, which is how a phone
gets to the same list.

## Made, not yet on the disk

An edit is answered once it's in the song's history file, which takes a few
milliseconds. When the disk is slow (or full, or gone) the answer comes within
two seconds all the same, with `not_on_disk` beside its fields: `{"not_on_disk":
"made, not yet on the disk: the disk is busy"}`. The edit is made: don't make
it again, go on with the next one. Session keeps trying to write it. A refusal
always means the edit was **not** made. To be sure everything is written, end
with `project_file.save_session`, which waits for it and says when it can't.

## Pointing in a window: `studio.point` and `session point`

`studio.point` (the `window` set; `session point` on the command line) drives
a window's pointer as the mouse does, on the window on screen, traced with
source `agent_pointer`: each step (`press`, `move`, `release`, `wheel`,
`wait`, with keys `held`) goes through the same tool host the mouse's events
go through, and the answer says what each step committed. A step goes to
what its target names:

| Surface | Targets | Answer |
|---|---|---|
| The arrangement | `x,y` (window points), `t=8.5,track=3` (`track=Bass`, `bar=5`, `ruler`, `down=0.9`), an anchor id (`item:110`, `item:110@end`, `lane:3`), `item[name=Kick Intro]` | the tools' acts, what's held, the gesture under way |
| The mixer | `mixer.fader[track=Bass]` (any control: `mixer.pan`, `mixer.mute`…, or `mixer.strip`), a strip's anchor id (`strip:<guid>@fader`), a point over its strips | `"on": "mixer"`, what its tool committed |
| The MIDI editor | `midi.note[pitch=60]` (`pitch` a number or `C4`; with `at=bar 3`, `name`, `note=<id>`, `selected=true`), `midi.empty[pitch=64,t=2.5]` (`t` quarter notes into the item; or `ticks=`, `bar=3`, `beat=3.2`, `at=bar 3`; refused on a note), `midi.velocity[note=7]` (the stem near its top), `midi.key[pitch=60]`, `midi.grid[grid=1/8]`, `midi.control[control=snap]`, an anchor id (`note:7`, `note:7@end`, `stem:7`, `row:60`; `midi:<id>` for any), a point over the editor | `"on": "midi"`, each committed action by name (`midi_item.*`, `midi_selection.*`, `midi_editor.*`), whether a drag is under way |
| Anything else in the window | an element by its attributes (`[data-title-drag=tempo]`, `[data-switch=mute]`, `[data-dock-divider]`, `dom:<selector>`), or a window point off the lanes, the strips and the editor | `"on": "window"`, the element `under` it, the actions the window ran (`committed`) |

A move or a release with no place of its own, or a window point anywhere,
stays with the surface its press went to, so a drag begun on the mixer or in
the MIDI editor ends there. What the MIDI editor does with a press and keys
held is its mouse map's (`midi.empty` + alt draws a note): `session point
--held alt --drag 'midi.empty[pitch=64,t=1]' 'midi.empty[pitch=64,t=2]'`
draws an E4 a quarter note long. A target only finds what's drawn: scroll or
zoom the editor (`midi_editor.set_midi_camera`) to reach a note off screen.

The last row is everything a mouse uses that isn't a canvas: the title bar's
tempo, position and rate drags and its buttons, the zoom sliders, the
progress scrub, the dock's dividers, edges and floating windows, the track
panel's buttons and the toolbars, the Track Manager, Media Bay and FX Bay,
the browser, the inspector, the notes panel, the Action List, Settings, and
the 3D stage's mouse camera (`[data-stage-3d=frames]`). Its steps are the
mouse's own events given to the live window's document (hover, press,
click, double click, capture, focus, then the handlers). A selector is the
`look --press` kind (`[data-a=b] [data-c]`, attributes only); a step
presses the first match that shows, at its middle, and `studio.look
{elements: true}` lists what's there. A drag begun on an element stays the
window's until it's let go, over the lanes too: a browser chip dropped on a
lane is a press on the chip, moves to the lane and a release.

```sh
session point --press "[data-title-drag=tempo]" --move "1197,20" --release   # the tempo dragged up
session point --press "[data-switch=mute]" --release                         # a Track Manager switch
session point --press "[data-dock-divider]" --move "800,500" --release      # a divider
session point --press "[data-title-drag=tempo]" --clicks 2                   # a double click: type the tempo
```

Only the main window's document is reachable (app-shell hands it over); a
pop-out answers that it isn't. What a handler runs later (on a timer, or the
frame after) isn't in that step's `committed`: read the state back.

## Several agents, each seen and stopped by name

An agent says its name with each call: `FTS_AGENT_NAME`, else what its MCP
client calls itself. Then, in the window it works in and for everyone in the
session:

- It is there as a person is, with its name, a colour of its own and a cursor
  on what it last worked on, until a minute after its last call.
- Its steps are said to be its (`Mix · Snare: volume …`), each with its Revert.
- It can't undo or redo a step that isn't its own (`undo`, `redo` are
  refused and say whose it is); `revert.revert_step` takes back one of its own
  wherever it is.
- The list of steps has it at the top with **Stop**: every call after that is
  refused until **Let in**. What it did stays.

A pass keeps an agent to less than everything:

```sh
session agent-pass --name Mix --may edit --for 240   # look | play | edit | all; minutes
session mcp --pass <the card it answers>             # the agent, started with it
session agent-pass --list                            # which hold, and who is stopped
session agent-pass --stop Mix                        # or --let-in Mix
```

`look` reads and looks, `play` also plays, `edit` also changes the song, `all`
also opens another song and changes this device's settings. The scope and the
time are looked at on each call, not once at the start: `not_for_this_agent`
says what is missing. Passes last as long as the app runs. They keep an agent to
its task; they are no wall between programs of one account on one computer.

An agent edits as the person whose window it works in: that person's role in
the session, their copy of the song and their undo.

## Looking at one part of the song

`studio.look` draws the window as it is. It also draws a view of your own
beside it, and the window on screen doesn't move:

| Field | What it does |
|---|---|
| `views: true` | lists the views (each screenset, its panels, what can be framed in it) and the themes |
| `view` | a screenset, by its name (`Mix`) or its number key |
| `span` | this much of the song across the arrangement: `{"bars": {"first": 17, "last": 24}}`, `{"seconds": {"from": 8, "to": 12.5}}` or `{"section": {"name": "Chorus", "nth": 1}}` |
| `tracks` | these tracks alone, by name or id, as tall as fits (the mixer: their strips) |
| `theme` | `pack` or `pack/theme` |
| `width`, `height`, `density` | the size to draw at |
| `at: [x, y]` | what's drawn at that point, as things of the song: `under.things` (each its anchor's kind, id and fields, topmost first), `under.seconds` and `under.bar` |

```sh
session look --view Edit --bars 17-24 --tracks "Kick In,Bass" --size 1600x900 --out look.png
session look --bars 17-24 --at 820,240      # which item is that, and in which bar
session look --views
```

`elements: true` lists every item, lane and strip drawn with its box, so a
place in the picture can be read either way.

## Notes on a song (shared)

`song_notes_write` and `song_notes_read` are the same two tools in every app's
MCP (`song-notes-lens`, joined into each app's surface; Signal's, docs/signal/mcp.md).
"Bridge: drums too loud in the monitors" is `song_notes_write {text: "drums too
loud in the monitors", at: {section: "Bridge"}}`. They store nothing of their
own: the song's own text is `Song.notes` in its song file (`library_put_song`),
and notes anchored to a place are the session's points of interest, so they are
saved with the session and every app reads them.

- `song_notes_read {song?}` → `{song: {title, id, text}, anchored: [{id, text,
  done, at: {seconds, bar, beat, section, nth}}]}` in time order.
- `song_notes_write {text, at?, id?, done?, remove?, replace?, song?}`: with
  `at` (`{section, nth}`, `{bar, beat}` or `{seconds}`) a note anchored there;
  with `id` that note's text, place or `done` changed, `remove: true` takes it
  away; without `at`, `text` is a new line of the song's own notes (`replace:
  true` makes it all of them).
- `song` is a title, for the song's own text (name it: with none, the song's own
  text reads `null`); the anchored notes are the open or pointed-at song's.
  Open the song first: for one only pointed at, the song's own text answers
  `unavailable` (its library read needs the live engine); the anchored notes
  read and write either way.

## Clips launched on the beat (`clip_grid.*`, `clip_launch.*`)

A song has a grid of clips beside its arrangement: a row for each scene, a
column for each track. A clip is one of that track's items, wherever it lies.
The grid is saved with the song and every change of it is an undo step
(`clip_grid.add_scene`, `set_clip`, `remove_clip`, `set_quantize`…). What plays
from it is the engine's, is never saved, and isn't in a render.

- `clip_grid.add_scene` with `{"id":1,"name":"Verse"}`, then
  `clip_grid.set_clip` with `{"track":4,"scene":1,"item":12}`.
- `clip_launch.launch_scene` with `{"scene":1}` plays the row from the next bar
  (`clip_grid.set_quantize` sets which beat), and starts the song when it's stopped.
- `clip_launch.stop_clips` silences what was launched;
  `clip_launch.back_to_arrangement` with `{}`, or `{"track":4}`, plays the song's
  own items again.
- `read.get_clips` is what each track plays, and what comes next.

`follow` in a clip (`{"after_bars":4,"to":"next"}`) is what it does by itself.
`clip_launch.record_clip {track, scene}` records on an armed track, and the take
fills the slot in whole bars. In the window it's **Clips** in the View menu.

## Checking the mix (`mix_check.check_mix`)

`mix_check_check_mix {}` lists what in the mix is silent, doubled, left over or
wrongly routed. It changes nothing. Each finding has `tracks` (ids), `what`,
`why` it is listed, and sometimes `fix`: the actions that would put it right,
for you to run or not.

| `kind` | Found when |
|---|---|
| `solo_on` | a track is soloed |
| `not_heard` | a track plays audio, and a mute, a fader all the way down, a muted folder, a VCA or a missing way out stops all of it |
| `silenced_by_effects` | (listening) sound goes into a track's effects and nothing comes out: a gate that never opens |
| `not_for_the_mix` | a track, or its folder, is named trigger, guide, click or cue and reaches the master |
| `doubled` | one output of an instrument on two heard tracks, a send that adds a track again to where it already goes with no effect on the way, or one recording on two tracks at one time with no effects |
| `cancelling` | (listening) a folder is 3 dB or more quieter than its tracks would be with nothing in common |
| `sample_level` | a sampled drum's mic (overheads, rooms) arrives 6 dB or more away from where the kit it came from has it beside its close mic |
| `key` | an effect listens to a key nothing feeds, or is fed one it doesn't listen to |
| `held_by_automation` | an envelope in trim/read holds a fader 0.5 dB or a pan 5 % or more from where the control shows it, start to end |
| `idle_effect` | one of our own effects is on and, as set, passes sound as it came: a mix of 0 %, a gain at 0 dB, a flat EQ |
| `bypassed_effects` | effects are bypassed. Nothing is removed for you |

- `{tracks: [3, 9]}`: only those and what's inside them.
- `{listen: {from: 30, to: 50}}` renders that stretch (seconds, two minutes at
  most) and adds the two kinds that take listening. Choose a part where
  everything plays. Without it, `not_checked` says what was left out.
- One that's meant: `script_state_set_script_state {section: "mix_check", key:
  <the finding's key>, value: "intended"}`. It stays quiet from then on, saved
  with the song; `{intended: true}` lists those too.
- A drum's kit is the one its preset says (`mix.swap_drums` writes it), else
  the loaded preset when it's the library's own, else the one kit beside the
  sound that has it. When that isn't sure, `notes` says "Can't tell which
  kit" and nothing is compared. `notes` also names audio that isn't heard on
  tracks called alt, old, print, di, reference and the like: not listed.
- A mute, a fader down, bypassed effects and a sample's level are asked about
  ("Is that meant?"): only a person knows. A master chain bypassed as a whole
  is not listed.
- Not found: hosted
  plug-ins that do nothing, a compressor that never reaches its threshold, and
  cancelling between tracks of different folders.
- In the app it's View › Mix Check (`command_toggle_mix_check {}`): the same
  list, each finding's track gone to, marked as intended, or put right by its
  press (a fix is one undo step). It listens to the time selected.

## Plug-ins and Signal on tracks

A track's chain is `effects_*`, owned by `{track: <id>}` (or `{input}`, `{item}`,
`"master"`). Layers are addressed **by name** (`Main` is the first; another is
`effects_add_layer {owner, layer: {id, name, blocks: []}}`), a block's `id` is a
decimal number, and its `kind` is `{signal: "eq"}` (one of Signal's own) or
`{plugin: …}`.

**What an effect of ours can be set to** is asked, not guessed:
`plugin_query_list_effect_kinds` (every kind), `plugin_query_describe_effect
{effect: "comp", filter}` (in the song or not: each setting's id, what it does,
lowest, highest, unit, default, the names of its choices; an EQ's 24 bands are
one entry, `gain_#`), and `plugin_query_list_effect_parameters {slot, changed:
true}` (what one in the song has been set to, its defaults left out).
`effect_settings_set_effect_settings {slot, settings}` sets by those ids: a choice by
name or by its place from 0, a number in the unit listed, a switch by `true`.

`effects_set_block_parameter` sets what the effect **holds**, which isn't
always the number shown (`held` in the listing, where it differs): a percent's
35 is held as 0.35, and an EQ's Q as 1.414 times the Q it is, so a saved
`q_1` of 1 is a Q of 0.71. `effect_settings_*` and every text read and take
the real Q; what saved songs hold, and how they sound, is as it was.

**Keying an effect from another track** is one action and one undo step:
`effect_settings_key_from {slot, from: <track>, band?}` makes the send, before
the source's fader and onto channels nothing else uses, sets the effect's key
to them and tells it to listen, as the insert's "Key from" does. `band` keys
one band of an EQ (give it a `dynrange_#`, or it has nothing to move) or of a
split compressor. `effect_settings_release_key {slot, band?}` takes it back.
An effect listening to a key nothing feeds (a gate so never opens), or fed one
it doesn't listen to, says so: `problem` in those two's answer, `keys` in the
answer of any other edit that leaves one so (a send removed, its track
deleted, a switch turned), `key_problem` in `plugin_query_list_effects`, and a
warning on the insert in the app. A hosted plug-in's own sidechain switch
can't be read, so nothing is said of one.

Signal loads on a track like a plug-in; Signal's own server
(`signal mcp`) is the rig.

## Proved on a copy of the recital (2026-12-11)

`apps/session/tests/integration/mcp.rs` copies two songs of the recital (Seven Nation Army,
209 tracks; Fire, with its written chart and lyrics) into a library under
`target/tmp`, serves it with `session mcp --library`, and does each job over
stdio; the recital's own files are checked unchanged at the end.
`SESSION_MCP_RECITAL` names another library; none on the machine: the jobs say
so and pass.

- **mix-a-song**: the Guide folder's fader halved moved the master from
  -31.84 to -37.88 LUFS (6.04 dB, measured over 10-14 s); muted, the master was
  silent. Kick trim -3 dB, pan -0.2, Drums folder 0.5, its send 0.8, an EQ block
  in a layer of its own set and bypassed, read back; the snapshot put the faders
  back; saved; a fresh server found them.
- **mix-drums**: the Drums folder's kit (Kick, Snare…); variants `as-is` and
  `flipped` of the kick's polarity; `listen_align_mics` rendered; an edit group
  of the kit's mics, kinds marked, hits detected, `edit_level` ran; the folder's
  fader set; a gate in the kick's chain; `before-drum-mix` put it all back;
  `drum-mix-v1` kept; saved and found again.
- **edit-and-comp**: an item split a minute in, the second part moved and the
  first slipped and faded; two lanes and a comp; one undo took the comp's area
  out; saved and found again.
- **prep-a-setlist**: the set reordered, a key, `segue` and a note on an entry,
  a song removed and put back, the guide read (Guide, Click, Cues, 120 bpm,
  COUNT-IN and SONGSTART markers), the set opened on its first song; the
  setlist file has it.
- **update-chart-and-lyrics**: Fire's chart read (`source: chart`), a lyric and
  a section's name changed, the name undone, the lyric kept; saved to the
  session; found again.
- **song notes**: written on a section, a bar and as the song's own, read back in time order, one ticked off, changed and removed, the song's own text in `Fire.song` and the anchored note in the saved session, found again by a fresh server.
- `session mcp` with none running says `no Session is running`; with one, it
  attaches to it and leaves it running.

## Known gaps
- **A song's own notes need the song open** (`song_notes_read`'s `song.text` is `unavailable` for a song only pointed at with `studio_use_song`); open it with `perform_open_setlist {from}`. Anchored notes don't need it.

- **The copy has no media.** The recital's sessions name audio on the owner's
  other drives, so a track that plays recorded audio measures silence (-200
  LUFS) and `edit_detect` finds no hits: the drum steps that depend on sound (an
  alignment's best delay, the leveling's strokes, the -23 LUFS lock on the real
  kit) are proved as calls and answers, not as sound. The real kit is
  Unbreakable (a 454 MB session and 9 GB of media on AudioHaven); it isn't
  copied by the tests.
- **`perform_go_to_song` on a headless server** answers after a minute that no
  window took it in; `perform_open_setlist {from}` opens a song at an entry.
- **A chain's layer is addressed by name, and a block's id is a number.** An
  effect or a parameter that doesn't exist is refused, naming what there is
  ([`docs/signal/mcp.md`](../signal/mcp.md), "What an agent can't put in a chain").
- **The guide isn't an action.** A song's click, count-in and cues are tracks
  and items; changing the structure doesn't regenerate them from the tools yet:
  edit the guide's items, or open the song in the app.
- Teams, events and lineups are reachable only through `run`, and are
  FastTrackStudio's to carry.
- A whole-song `listen_measure_mix` takes minutes on a real kit; measure a
  section and keep the whole-song measure for the end.

### Master history

Open **Loudness…** beside the master or press Ctrl+Alt+H. The window measures
a stereo render of the open mix: the time selection if there is one, else the
loop when it's on, else the whole song. **Song** at its top measures the
whole of it then. Each point covers 100 ms. The white trace
is integrated LUFS so far, blue is short-term LUFS (the last 3 s, those before
a selection or loop too, as in the song) and orange is the true
peak within that interval. Point or click to find the highest peak in a
column. Left and Right move one reading, Enter seeks and Escape closes.
Reopen to measure edits. Missing inserts follow the same fallback as a render.

Use `mix.master_history` with no arguments for the same measurements.
Each point has `seconds`, musical `position` (such as `4.2.25`), `integrated`,
`short_term` and `true_peak`. Silence or an unavailable reading is null.
Send the point's seconds to `transport_seek`.

## Mixing with envelope lanes

In the arrangement, right-click a track and choose **Automation** or press
Ctrl+Alt+A. With no track selected the shortcut opens MASTER. The list
includes sends and effects on that strip. Show, arm and bypass are independent.
The × removes the envelope and its points in one undoable step. Click a lane
name to return to the list. Ctrl+Alt+L shows the last fader, send fader or
built-in effect control moved in this window. An existing lane keeps its arm
state. A new lane is armed. Use Touch for the time under your hand, Latch to
hold the final value to stop, or Write to write during playback.

Ctrl+Alt+P cycles the selected strip’s visible lanes and picks the nearest
point to the edit cursor. Use [ or ] to move to the previous or next point.
Hold Shift to extend the selection. The header shows the selected value.
In a volume lane the bright line marks 0 dB and the faint line marks half
gain (about −6 dB). Drag above the bright line to boost the signal.

Drag on empty lane space to select points. Shift-click adds to the selection
and Ctrl-click toggles a point. Drag a selected point to move the group.
Ctrl+Shift-drag vertically to scale around the middle of its value range.
Double-click a point to reset it, Alt+double-click or Enter to type its value
in dB or percent. Pan is signed, with zero in the centre. The popup shows
the position as bar, beat and hundredths of a beat, for example `4.2.25`.
Alt+Shift-click deletes one point. Right-click a point for segment shapes
and scaling.

| Keys with points selected | Edit |
| --- | --- |
| Ctrl+A | Select the whole lane |
| Left / Right | Move by 0.01 of the envelope's time unit |
| Up / Down | Move by 0.5 dB or 0.01 of the stored value |
| Shift+Up / Shift+Down | Scale by 1.25 or 0.8 |
| 1 through 6 | Linear, hold, S curve, fast start, fast end, Bézier (+50%, Shift+6 for −50%) |
| Ctrl+C / Ctrl+V | Copy the selection and paste on that lane at the edit cursor |
| Delete or Backspace | Remove the selection as one edit |
| Escape | Clear point selection |

In Session MCP use the `run` tool. Read `read.get_project` and pair each
envelope's `points` with `point_ids` in order. Use those ids even after a
point changes position. For example, these are successive calls for two
points on envelope 7 in the open window.

```json
{"name":"timeline.show_all_automation","args":{"on":true}}
{"name":"automation.show_envelope","args":{"id":7,"visible":true}}
{"name":"timeline.select_envelope_points","args":{"set":{"envelope":7,"ids":[2,3]},"how":"only"}}
{"name":"automation.set_shapes","args":{"set":{"envelope":7,"ids":[2,3]},"shape":"bezier","tension":0.35}}
{"name":"timeline.copy_envelope_points","args":{}}
{"name":"timeline.set_edit_cursor","args":{"at":12}}
{"name":"timeline.paste_envelope_points","args":{}}
```

`timeline.show_last_touched` takes no arguments. For an address you know,
use `automation.automate`. The other manager actions are
`automation.set_track_mode`, `automation.set_envelope_armed`,
`automation.set_envelope_bypassed` and `automation.remove_envelope`.
`automation.move_points` and `automation.scale_points` take the same
`set`. Use `automation.move_point` with the exact stored value and shape.
For a live ride, bracket `automation_writing.touch_value` calls with
`automation_writing.begin_touch` and `automation_writing.end_touch`,
using the touch id returned by the first call. Play before beginning the
touch and stop to finish the pass.

### Automation items

Right-click an envelope lane, or press Ctrl+Alt+I on the selected lane at
the edit cursor. Choose **From time selection** or **From points**. The
source envelope stays in place. Bypassing or removing an item reveals it.

Drag the item to move it. Drag an edge to trim, Alt-drag the right edge to
stretch, or hold Shift to ignore the grid. Double-click inside to insert a
pool point, drag a dot to change it, and Alt+Shift-click to delete it.
An ∞ marks a shared pool. **Duplicate** makes an independent copy. **Pooled
copy** shares edits to the curve until **Unpool**. Right-click at the cut
for **Split here**. **Glue to next** prints the played curve through the
following item. Choose a note length before choosing a shape. The period
uses the tempo at the start of the item. Copies share the generated
period and keep their own loop switches.

Tab and Shift+Tab step through the menu. The arrow keys move between rows
and columns. Enter applies the highlighted action and Escape closes the
menu. Select Baseline or Amplitude and type a percentage, then press Enter.
Double-click resets the level. Alt+double-click selects it for typing.

Click the track mode label to open its manager. Shift-click toggles the
track envelopes directly. Right-click a track or strip control, a send or an effect knob to reach
its envelope. For a hosted plug-in, move a control in its editor, open the
manager with Ctrl+Alt+A and right-click **Show last touched**. Ctrl+Alt+L
shows that envelope directly. **Over** in the manager draws a lane over
its track. Turn **Over** off to edit the lane at full height.

Read `automation_items.items` and `automation_items.pools` in
`read.get_project`. Use the returned ids in subsequent Session MCP calls.
For example, for envelope 7 with a time selection and the resulting item 1,

```json
{"name":"timeline.edit_automation_item","args":{"edit":{"kind":"capture","envelope":7,"points":false}}}
{"name":"timeline.edit_automation_item","args":{"edit":{"kind":"shape","id":1,"wave":"sine","denominator":8}}}
{"name":"timeline.edit_automation_item","args":{"edit":{"kind":"stretch","id":1,"end":12.5}}}
{"name":"automation_items.split_automation_item","args":{"id":1,"at":10,"new_id":2}}
{"name":"timeline.edit_automation_item","args":{"edit":{"kind":"glue","id":1}}}
```

The `timeline` actions take song seconds. The `automation_items` actions
use the envelope’s timebase. A pool’s points are relative to its start.

### Effect rides

For a repeatable ride, automate a control on the running effect. Prepare
the circuit and latency before playback. An envelope cannot load a model
or make the graph change its delay in the middle of a block. A switch
can work between compatible settings and stay put at other settings.

| Built-in effect | Settings that can require a new graph or loaded model |
|---|---|
| Bass Channel | Transpose |
| Bass enhancer | Oversampling |
| Compressor | Lookahead, oversampling |
| De-esser | Lookahead |
| Delay, reverb | Profile, including changes to the convolution source |
| EQ | Model, character, phase mode |
| Gate | Style |
| Microphone | Source, models, dual and stereo routing |
| Modulation | Circuit |
| Tuning | Voice and latency |
| Pitch | Algorithm |
| Saturation | Profile, multiband mode and band layout |

Amp Sim, Limiter, Neural Amp, Transient and Unison also
accept rides. A control on an inactive band or unloaded model can have
no audible effect. For a hosted plug-in use its published parameter id.
A whole Signal chain and its macro controls do not expose individual
internal parameters in this menu.

### Focus the mixer

Use `mixer_view.show_only` with `{"track":7,"vca":true}` to spill the
followers of VCA 7, or `{"track":7}` for folder children and bus inputs.
Pass `{}` to show all. Ctrl+Alt+V toggles the selected strip and Show all.
This view belongs to the window and leaves arrangement folds alone.

### Compare inserts

Open the inserts menu → Compare and performance, or press Ctrl+Alt+B
on a selected track. Store A, change settings, then use A ↔ B to exchange
the two settings. The alternate lives in this song window. The exchange
is one undoable edit. Changing the insert list requires a fresh Store A.

Use `mixer_view.compare_inserts` with `{"track":7,"operation":"store"}`
and then `{"track":7,"operation":"swap"}`. Omit the track for the master.
Operations `show` and `close` control the window. The performance query
includes `inserts`, keyed by slot, with [latency in samples, CPU percent].
A chain processed as a unit has no separate meter per block.

### Mix snapshots

Open Master → Mixes → Snapshots or press Ctrl+Alt+S. Choose Whole mix
or Selected, choose the settings, and name the mix. Recall uses the same
controls to narrow a saved version. A selected folder includes its children.
Automation includes the strips’ envelopes, pooled curves and placements.
Recalling part of a shared curve leaves the other tracks playing their edit.

The snapshot last stored or recalled is marked "The mix is here", or "The mix
has changed since" once a setting it keeps is moved, or a track, send or effect
is added.

A recall leaves what was made since the snapshot as it is: its tracks, sends
and effects, and their automation. The bottom line and the list of steps say
how many: "Back to “Mix 1”, 2 newer tracks left as they are". An agent's
answer names them in `newer` (`tracks`, `sends`, `effects`), and in `missing`
what the snapshot has and the song no longer does. A track's output is one of
its settings and is put back, unless it goes to a track made since. Compare
and Compare A/B play the mix as it was: effects and sends made since are off for
that long, and `switched_off` names the effects. A track made since goes on
playing.

`mix_snapshot.take_snapshot` takes an id, name, optional scope (track ids)
and optional only (categories). For example, recall the level and envelopes
of track 7 via `mix_snapshot.recall_snapshot` with
`{"id":1,"scope":[7],"only":["volume","automation"]}`.
Omit scope and only to restore all the settings kept in that snapshot.

Compare A/B renders up to 12 seconds from two offline copies, one current and
one with the saved version recalled: of the loop when one is on, never past
its end (a loop shorter than a second is repeated to fill one), else from the
cursor. It turns the louder excerpt down to match the quieter one. Both
buttons start the excerpt again.
Use `mixer_view.mix_versions` with `{"operation":"prepare","id":1}`,
then `{"operation":"status"}` for the original integrated LUFS readings.
Use operations `a`, `b`, `stop`, `show` and `close` for the monitor and window.

### Printed returns

Choose Mix live from here on a track or mixer strip, or Ctrl+Alt+U on
the selected track. Review which returns and inserts are involved.
Live with replacements uses available substitutes and keeps the originals
offline. Back to print returns to the printed audio. It leaves any shared
bus live while another live path still needs it. A source change marks
affected prints out of date. A supplied print remains available to compare.

Use `mixer_view.print_path` with `{"track":9}` for a preview. Review
`path`, `plugins` and `replacement` before sending the same track and
`operation` set to `live`, `replace` or `restore`. The switch is one undo step.

### Drum sample polarity

Align microphones (Ctrl+Alt+J) opens Samples against close mics for a
selected drum folder with paired sample returns. It reads whole individual
48 kHz WAV returns and compares mono attack sums at the track faders.
The median 24 ms attack shows the correlation and level change relative
to the mics alone. A silent return is flagged. No change is preselected.

Use `mix.align_tracks` with `{"tracks":[4],"samples":true}`. To flip only
the suggested returns you choose, include `"apply":true` and
`"flip_samples":[11,20]`. The strip polarity works while a sample print
is active. Switch its parent buses to live to hear it through the mix.
