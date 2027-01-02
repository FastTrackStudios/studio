# Signal's MCP server: an agent working a rig

`signal mcp` is Signal's own MCP server: what an agent needs to build a
song's rigs, program the patch changes that fire as the song plays, keep
notes for the song, and check it all, against the real song data. It is
Studio's server (`features/control/agents/studio-mcp`) with Signal's profile
(`studio_mcp::SIGNAL`): Signal's name and instructions, the rig's tool sets
and a prompt for each job below. It is built the way
[`ignition mcp`](../ignition/mcp.md) is, with a lens
(`features/control/agents/signal-lens`) where Ignition has the lighting lens.

## What Signal exposes today

Written before the profile (2026-12-11), and what was added:

| What | Where it lives | An action today? |
|---|---|---|
| A track's chain: layers of blocks, settings, macros, wet, bypass | `signal` through `effect-chains`: `effects.*`, `effects_read.*` | yes |
| Presets (block, module, layer, chain) | `signal::PresetAction`: `presets.*` | yes |
| Scenes of a song | `mix_snapshot.*` | yes |
| Sends, outputs | `routing.*`, `read.get_project`'s `sends` | yes |
| **Patch changes**: "from here, play this sound", by name | `patch-change`: an item of kind `patch` on the rig's track; the engine plays them as stepped points on the Signal fx's `patch` value (`studio-engine`'s `automate.rs`), so they fire with the transport | items yes (`item.*`); **no tool for them**: `signal.*` (the lens) |
| The rig (profile: stacks, patches, switches) | the track's Signal fx holds the profile as its state (`patch-change-local`'s `LocalRig`) | as `effects.*` blocks; `signal.set_rig` makes one |
| Which patch plays now | the audio side's `LivePatches::playing()` | **no**: `read.get_rigs` is added here (one read) |
| Notes | `Song.notes` in the song file; `points_of_interest` in the session; set entries' notes | yes: `song_notes.*` (below) |
| The Signal app's own profiles in Signal's home (`signal-performance-store`), `PerformAction` | the app | no: not in the table |
| **The window, live** (2026-12-12): the set open and its songs, where it is (song, section), the rig loaded or not, the profile's patches and the one playing, each song's cues (`cues.json` in Signal's home) | `signal-assembly`'s `Desktop`, on the window's thread | yes: `signal_live.*` (contract `features/signal/performance/signal-live`), served by the window's own control socket alone |
| Plug-in lists and parameters (`plugin_query.*`) | `plugin-hosting` | our own effects': yes (`list_effect_parameters`, `describe_effect`, `list_effect_kinds`); a hosted plug-in's, and its editor: not served by a headless engine |

Signal's window (`apps/signal` → `signal-assembly`) runs no engine, but it
serves a control socket of its own (since 2026-12-12) for its live state
alone: `signal_live.*` (below). A song's session is worked where the action
table works it: on a song's session, whose tracks' inserts *are* Signal chains
([`docs/apps.md`](../apps.md), "Signal and DSP"), served by a headless
engine launched as Signal (`studio::launch::Product::Signal`: the same
library Ignition and Session are launched from, until each app has an action
table of its own). That engine runs on a clock of its own (`--null`: real
time, no sound card), so the transport plays and patch changes fire.

## Register it

```sh
claude mcp add signal -- signal mcp --start
```

| Machine | Command |
|---|---|
| a build on battleship | `claude mcp add signal -- /run/media/Development/<worktree>/target/debug/signal mcp --start` (`cargo build -p signal-app`) |
| No Signal open, a library folder | `claude mcp add signal -- signal mcp --library <folder> --setlist <id>` |

- **Which app it attaches to.** The newest running *Signal* for this user,
  found by its control socket's card (`app: "Signal"`). A Studio, a Session
  or an Ignition beside it is never chosen; with none, it says which apps
  are running and that `--start` starts a headless Signal (left running for
  the next). `--socket <path>` names one exactly.
- **The window or a headless Signal.** Both cards say `app: "Signal"`. The
  window's `hello` lists its one window with `kind: "signal-window"`
  (`signal_live::WINDOW_KIND`), and the server then serves Signal's *window*
  profile (`studio_mcp::SIGNAL_WINDOW`, picked by `studio_mcp::attached`):
  `signal_live` from the start, its own instructions and prompts
  (`run-the-show`, `set-song-cues`). Attached to a headless Signal
  (`--start`, `--library`), it serves the session profile as before. The
  window answers `signal_live.*` and refuses every other action (`not
  served`); `look` is refused too (the window is drawn on its own thread
  only). With the window and a headless Signal both running, the newer is
  chosen: `--socket` picks one.
- **The window serves its socket** at start, standalone and as a Remote
  device (`--follow-session`, `--remote-device`); a controller
  (`--control`) and `signal shot` serve none. Requests are answered on the
  window's tick (every 50 ms) through a channel (`signal_assembly::Agents`),
  never on the real-time thread.
- **`--library <folder>`**: a headless Signal of the server's own over a
  library (`<folder>/Songs`, `<folder>/Setlists`), stopped when the server
  ends. Work on a **copy** of the songs this way, never on the owner's
  live library.
- `--tools a,b` chooses the sets offered from the start; `--http
  127.0.0.1:<port>` serves streamable HTTP instead of stdio.
- Built by default (the `agent` feature); a phone's or the web's build leaves
  it out with `--no-default-features`.

## What it offers

| Set | Holds | Offered at the start |
|---|---|---|
| `signal_live` | the window, live: `signal_live_get_state`, `_get_profile`, `_get_cues`, `_choose_song`, `_step_section`, `_go_to_section`, `_play_patch`, `_load_rig`, `_unload_rig`, `_play_from`, `_edit_cues`, `_set_song_cues`, `_get_macros`, `_set_macro` | yes, attached to the window (alone); no, attached to a headless Signal |
| `signal` | `studio_use_song`; **the lens**: `signal_song`, `signal_rigs`, `signal_set_rig`, `signal_changes`, `signal_change`, `signal_clear`, `signal_check`; **notes**: `song_notes_read`, `song_notes_write`; `read_get_rigs`; the transport (`transport_play`, `_stop`, `_seek`); the set, project and chart reads; `effects_read_*`; a block's common edits (`effects_add_block`, `_remove_block`, `_move_block`, `_bypass_block`, `_set_block_wet`, `_set_block_parameter`, `_set_block_unloaded`; several settings at once by name, in the units shown: `effect_settings_set_effect_settings`, and what there is to set: `plugin_query_describe_effect`; keyed from another track in one step: `effect_settings_key_from`, `_release_key`); chain and block presets (`presets_*`); the scenes (`mix_snapshot_*`); `routing_set_send_level`; undo, redo, save | yes |
| `signal_chain` | replacing a chain (`effects_replace_chain`) or a block whole, renaming, resetting, macros, `effects_move_block_to_chain`, analysis, module and layer presets | no: `tools {sets: ["signal_chain"]}` adds it |
| `signal_layers` | layers, modules, mix phases, layer sends and trigger | no |
| `signal_routing` | all of `routing` | no |
| `signal_automation` | `automation` (envelopes and their points) | no |
| `setlist`, `transport`, `session`, `listen` | the rest of each; `listen` measures levels | no |

Never offered: the lights', the mixer's, editing's, MIDI's, comping's, the
chart's and the window's sets (and Studio's own list doesn't grow by
Signal's: `signal*` sets are left out of `studio mcp`). `run` still reaches
any action by name, and `actions` searches them all.

**Sizes** (`tools/list`, in characters; a client holds about 150,000).
Attached to the window: 13,731 (17 tools) in `studio-mcp`'s test, 15,600
(20 tools) from `signal mcp` over a real socket
(`apps/signal/tests/integration/window_mcp.rs`); `signal` + `signal_live` together
65,078.
Studio's `core` + `lighting` is 146,000 and its full list over 170,000;
Signal's start list is 57,453 (52 tools; `effects_add_block` alone is
11,400 for its `Block` schema); each set asked for beside it stays under
150,000 (`signal_chain` 122,021, `signal_layers` 113,339, `signal_routing`
67,892, `signal_automation` 124,667). Held by `studio-mcp`'s
`signal_offers_the_rig_alone_and_its_start_list_fits_a_client` (start list
under 60,000) and `each_set_signal_offers_on_request_fits_a_client_beside_the_start_list`.

## Patch changes to a plug-in or hardware

A rig that knows program numbers, not names, is told by program change:
Signal as a plug-in on the track, another plug-in, or hardware on the
track's MIDI output. The track says which program each sound is:

`note_map_set_note_names {owner: {track: 3}, map: {name: "Pedalboard",
programs: [{name: "Verse", program: 3}, {name: "Chorus", program: 40, bank:
261, channel: 9}]}}`

(`set_note_names` replaces the whole map: keep its `rows`.) A patch change
item asking for "Chorus" then sends the bank and the program at its start,
and a start further on catches up with it. Another rig needs only its own
numbers under the same names; the song's items stay. The track's own Signal
fx answers first for a sound it has.

An item's `value.<name>` (0 to 1) turns the track's macro knob of that name
from its start until the next item that sets it.

## The lens: patch changes at sections and bars

A patch change says "from here, play that patch", by its name, and holds
until the next (a program change). Programmed like Ignition's
`lighting_change {at: {section, nth}}`:

- `signal_song {at?}`: the sections in seconds, bars and beats, the tempo,
  where the song is (`at`, else the transport's place when stopped) and for
  each rig the patch playing there, since when, the patch **next**, and the
  patch each section opens on. Read it first.
- `signal_rigs`: each rig's stacks, patches (name, id, blocks), the patch it
  opens on and, from the engine, the one playing **live**.
- `signal_set_rig {name, stacks: [{name, patches: [{name, blocks: [{kind,
  params}]}]}], track?, input?, opens_on?}`: a rig made as a Signal fx on a
  live instrument track (a new track named after it unless `track` is
  given: input `input`, armed, monitored, writing nothing, as the engine's
  own rigs are). A rig already on the track is replaced whole.
- `signal_change {at, sound, track?}` / `{changes: [...]}`: `at` is
  `{section, nth}` (a section's first bar), `{bar, beat}` or `{seconds}`.
  It answers each change with where (bar, beat, section) and what was there.
  Refused, naming the patches the rig has, for one it lacks; naming the
  sections, for one the song lacks. `signal_clear {at}` takes one away.
- `signal_changes`: everything programmed, in time order.
- `signal_check`: the changes against the rig and the chart: patches the
  rig lacks (error), two at one place (error), changes off a bar line,
  muted, outside the song, one that changes nothing, the chart's sections
  the session lacks or of another length, and what every section plays.

Saved with `project_file_save_session`, they fire by themselves as Session's
transport plays: `studio_use_song` with none (the open song is the one the
transport plays), `transport_seek`, `transport_play`, `read_get_rigs` says
which patch is playing.

## Song notes

Notes belong to FastTrackStudio's gig prep, and Session and Ignition read
them too. There was no notes tool and no store of Signal's own is made; the
contracts every app shares already hold them:

- **the song's own notes**: `Song.notes` in its `.song` file (`song`
  contract), written with `library.put_song`: "Capo 2 for the acoustic.";
- **notes on a place in the song**: the session's `points_of_interest`
  (`marker`: seconds, a note, done), written with `points_of_interest.*`.
  Anchored to a section (and its nth), a bar and beat or seconds.
  A set entry's own notes (`set_entry_notes`) stay the set's.

Two tools in one shape, the same in every app's MCP
(`features/control/agents/song-notes-lens`, `song_notes_lens::Notes`):

- `song_notes_read {song?}` → `{song: {title, id, text}, anchored: [{id,
  text, done, at: {seconds, bar, beat, section, nth}}]}`;
- `song_notes_write {text, at?, id?, done?, remove?, replace?, song?}`:
  with `at`, a note anchored there; with `id`, that note changed, ticked off
  or (`remove`) taken away; without `at`, a line added to the song's own
  notes (`replace` for all of them).

The song's own are in the song file at once; an anchored one is in the
session text (`points-of-interest`) once saved.

## What an agent can't put in a chain

A chain holds any name, so a misspelt one would be kept and do nothing. The
engine checks a request from outside the app before it runs
(`Engine::run_from_outside`, over `effect_making::Vocabulary`), on the open song,
on a song named by `studio_use_song` and in a batch, over MCP and HTTP alike:

- **A built-in kind that doesn't exist** (`effects.add_block`, `replace_block`,
  `add_layer`, `replace_chain`, a rig's patches in `signal_set_rig`) is refused
  as `no_such_effect`, with the nearest kinds there are in `nearest` (all of
  them when none is near).
- **A parameter a built-in doesn't have** (`effects.set_block_parameter`,
  `edit_block`, `assign_macro`, or in a block's `params`) is refused as
  `unknown_parameter`, with `nearest` and everything it `has` (a numbered family
  once: `freq_1…freq_24`). By name or by number; a block on an `algorithm` has
  that algorithm's.
- `block` says which: a block's id, or `7/clean/clean/eq-1` for one inside the
  rig on block 7.

Not refused: a third-party plug-in this machine lacks, and its parameters (a
session may name one from another machine); an EQ's and a NAM's old parameter
names, which still play; and anything a chain already holds when it is
written again. Opening a session never asks: one saved with a kind nobody makes
opens as it is, and `check-a-rig` finds it.

## The jobs (each a prompt)

| Prompt | The calls, in order |
|---|---|
| `build-a-rig {song, rig}` | `studio_use_song` → `signal_rigs` → `signal_set_rig {stacks…}` → `signal_rigs` (read back) → (a block's own chain: `effects_add_block`, `_set_block_parameter`…) → save |
| `program-song-changes {song, changes}` | `signal_song`, `signal_rigs` → `signal_change {changes: [{at: {section, nth}, sound}…]}` → `signal_check`, `signal_changes` → `project_file_save_session` → hear it: `transport_seek`, `transport_play`, `read_get_rigs`, `transport_stop` |
| `write-song-notes {song, note, where}` | `song_notes_read` → `song_notes_write {text, at?}` → `song_notes_read` → save |
| `make-a-preset {song, from, name, onto}` | `effects_read_get_chain` → `presets_save_chain_preset` (or `_block_`, `_layer_`, `_module_`) → `presets_load_chain_preset` (puts the chain there and answers it, its blocks numbered) → `presets_rename_preset`, `presets_delete_preset` → save |
| `check-a-rig {song}` | `signal_check`, `signal_changes`, `signal_rigs` → `effects_read_list_chains`, per block: kinds that don't exist (in an old session), plug-ins that may be missing, blocks off → sends followed to an output → levels → a report, no changes |

## Proved on a recital song (2026-12-11)

`apps/signal/tests/integration/mcp.rs` runs each job over stdio against a copy of a real
recital song's session text (the vault's Fire, 177 tracks, 59 sends, read
only; the repo's copy of another recital song stands in when the vault isn't
on the machine), made into a library under `target/tmp` and served by
`signal mcp --library`, which starts a headless Signal of its own on it and
stops it when the server ends. The vault is never written; the children's
home, data and runtime folders are the test's own. All eight tests, 7.2 s.

- **Patch changes fire by themselves** (`patch_changes_programmed_at_a_section…`):
  a rig of two patches made; a change at a section (by name and nth) and one
  at a bar, answered with the same bar and seconds as the sections' own;
  a patch the rig lacks and a section the song lacks refused with what to
  read; a change off a bar line found by `signal_check` and cleared; saved;
  **a fresh server, the song played by its transport**: from 0.6 s before the
  first change the rig's patch (read from the engine's own rig) goes
  `clean/clean` → `lead/lead` by itself, stopped at ≥ the change's second
  and within 3 s of it; from 0.6 s before the second, `lead/lead` →
  `clean/clean` the same way.
- **Notes** (`an_agent_saves_notes_for_a_song…`): a note on a section ("switch
  to the lead patch early, tone is too bright") lands on the section's first
  bar, another on a bar inside it, the song's own written a line at a time;
  read back in time order; one ticked off, one changed and removed (a gone
  one refused); the song file holds the song's own text at once, the session
  file the anchored one after a save; **a fresh server reads them all back**.
- **build-a-rig** (chain level): an EQ, a compressor and a reverb added as one
  batch, their settings and bypass read back; refusals say what to read; an id
  another chain has refused; a move undone; saved; found again.
- **make-a-preset**: a chain saved, a block saved alone, the chain loaded and
  put on another track with `effects_replace_chain`, a preset renamed,
  deleted, a missing one refused.
- **scenes**: a scene per section (`mix_snapshot_*`), recalled by number,
  updated, renamed, saved and found again.
- **check-a-rig**: a kind nobody made (in a session saved with it; added now, it's refused), a ghost plug-in and a bypassed block
  found from the chains alone; a send's level changed and read back.
- **attach**: with only a Studio running, `signal mcp` refuses and names it;
  `--start` starts a headless Signal; with a newer Studio beside it, the next
  `signal mcp` attaches to the Signal.

## The window, live (`signal_live.*`)

Each action is checked by its rule (`signal_live::LiveAction::check`, tested
with plain values) against what the window shows, then done the way the
screen and the pedal do it:

| Action | Does | Refused |
|---|---|---|
| `get_state` | the set's songs (number, title, sections), where it is (song, section, its patch), the rig (`unloaded` with why the last Load failed, `asked`, `playing` with profile and device), the patch playing | |
| `get_profile` | the stacks and their patches (`id` is `stack/patch`, and the name) | |
| `get_cues {song?}` | a song's sections and patches (none: the song the set is on) | no set, no such song |
| `choose_song {song}` | to its first section, its patch played | no such song (the set's songs named) |
| `step_section {back?}` | one section on or back, as the pedal's step switch | no set |
| `go_to_section {song?, section, nth?}` | to a section by number or name (`nth` of that name) | no such section (its sections named), a song with no cues |
| `play_patch {patch}` | that patch now, by name or id | no rig, a patch the profile lacks (its patches named) |
| `load_rig` / `unload_rig` | Load and Unload | loaded already / nothing loaded; `rig_failed` with why |
| `play_from {port, on}` | that MIDI input of this computer played from, or not (`keyboards` in the state has them all); kept in the setup | no rig, no such input (those there are named) |
| `edit_cues {song, edit}` | one section: `set_patch`, `rename`, `add`, `delete`, `move` (sections numbered from 1) | no such section, a place past the end, a patch the profile lacks, a blank name |
| `set_song_cues {song, cues}` | a song's cues whole (one with none yet) | as above; more than 64 |
| `get_macros` | the playing patch's macros in the bar's order: each one's name, `value` (0–1) and what it `moves` (block, parameter, the value at 0, at 1, and now) | |
| `set_macro {name, value}` | a macro (any case) to `value`, as the bar turns it: the parameters it moves sent to the rig, the profile saved, the screen following | a macro the patch lacks (its macros named), a value outside 0–1 |

Moving through the set plays the section's patch on the rig at once and
hands it to the pages as the pedal does (the same patch played twice is no
change). Cue changes go through the sheet's one write path (the one the sidebar
uses): `edit_cues` by `SignalHost::edit_cues` (`signal_cues::apply`), a
whole song by the desktop's `save_sheet`; Signal's `cues.json`, the file
before kept as `cues.json.bak-<seconds>` (the last few), other songs' cues
left.

## Known gaps

- **No picture of the window**: its `look` is refused.
- **The window's switches, blocks and tuner** aren't actions: patches,
  sections, songs and Load are.
- **Profiles in Signal's home** (the store the app lists) can't be loaded
  into a song by name: `signal_set_rig` makes a rig from stacks and patches
  given in the call.
- **Where the song is while playing** isn't readable: `read_get_transport`
  gives the place it started from. `signal_song` says what plays at an `at`
  you give; `read_get_rigs` says what the engine plays now.
- **The transport plays the open song.** `studio_use_song` with a title
  points calls at a song's document (a song that isn't open can't be played,
  and the call is taken without a refusal); point back with `{song: null}`
  to play.
- **A patch change fires from an instrument track.** The rig track is armed
  and monitored on a sound card input; with nothing on that input the
  change still fires (the headless Signal has no card), but only a track
  made by `signal_set_rig` is known to.
- **A change inside a section** (`at: {bar, beat}` off the section's first
  bar) is allowed and flagged `mid_section` (or `off_the_bar_line`); the
  chart's own bars are not read for cues beyond the sections' names and
  lengths.
- **`presets_load_*` puts nothing anywhere**: it answers the preset's chain
  (it is listed as changing). `effects_replace_chain` with the answer, its
  block ids renumbered, is how a preset gets onto a track.
- **Missing plug-ins** can't be told from the engine: a headless one hosts
  none; check-a-rig flags every `plugin` block not
  marked unloaded.
- **An algorithm that doesn't exist isn't refused**: it may be one this
  machine hasn't downloaded, so its parameters aren't checked either.
- **Levels**: `listen_measure_mix` needs the song's audio; a library copied
  without its media measures silence.
- **Shared files touched** (the integrator's): `read.get_rigs` is one new
  read in the actions table (`features/control/actions`) and `studio-engine`
  (`parts/session.rs`, its routing line); the root `Cargo.toml` has the
  three new crates (`signal-lens`, `song-notes-lens`, `song-place`).
  `cargo test -p actions the_catalog_names_every_action…` is red on the base
  (`library`'s `set_song_stage` against its enum's `set_stage`), not by this.
- **Build**: the `agent` feature (default) links Studio's library with its
  window feature (it doesn't build without), like Ignition and Session do
  until each has its own crates. The phone's and the web's builds of Signal
  leave it out (`--no-default-features`), which `scripts/bundle/ios.sh`
  passes.
- **Layout**: `cargo xtask layout` is red on this branch's base (510
  problems); this adds `signal-app → studio` (the edge Ignition and Session
  have) and `signal-app` to the recompile sets of `studio` and `studio-mcp`.
  Not recorded: only the integrator records.
