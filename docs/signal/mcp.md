# Signal's MCP server: an agent working a rig

`signal mcp` is Signal's own MCP server: what an agent needs to build a
song's signal chains, save them as presets, program the scenes a song moves
between, and check a rig, against the real song data. It is Studio's server
(`features/control/agents/studio-mcp`) with Signal's profile
(`studio_mcp::SIGNAL`): Signal's name and instructions, the rig's tool sets,
and a prompt for each job below. It is built the way
[`ignition mcp`](../ignition/mcp.md) is.

## What Signal exposes today

Written before the profile, so the profile offers what exists and nothing
new (2026-12-11):

| What | Where it lives | An action today? |
|---|---|---|
| A track's chain: layers of blocks, their settings, macros, wet, bypass | `signal` (the contract) through `effect-chains`: `effects.*`, `effects_read.*` | yes, served by the engine on a song's session |
| Presets (block, module, layer, chain) | `signal::PresetAction`: `presets.*` | yes |
| Scenes of a song | `mix_snapshot.*` (every chain's settings and the sends, taken and recalled by number) | yes |
| Sends, outputs | `routing.*`, and `read.get_project`'s `sends` | yes |
| Parameter changes at a bar | `automation.*` | yes |
| The live rig: profiles, stacks, patches, switches, `PerformAction` | `signal-performance` (+ `-store`, `signal-rig-link`) | **no**: the Signal app's own model, not in the action table |
| Patch changes per song and section | `patch-change` (items) | **no** |
| Plug-in lists and parameters (`plugin_query.*`) | `plugin-hosting` | in the table, **not served** by a headless engine |

Signal's window (`apps/signal` → `signal-assembly`) serves no control socket
and runs no engine. So `signal mcp` works the rig where the action table
works it: on a song's session, whose tracks' inserts *are* Signal chains
([`docs/apps.md`](../apps.md), "Signal and DSP"), served by a headless
engine launched as Signal (`studio::launch::Product::Signal`: the same
library Ignition and Session are launched from, until each app has an action
table of its own).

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
| `signal` | `studio_use_song`, the set, project and chart reads, `effects_read_*`, a block's common edits (`effects_add_block`, `_remove_block`, `_move_block`, `_bypass_block`, `_set_block_wet`, `_set_block_parameter`, `_set_block_unloaded`), `effects_replace_chain`, the chain and block presets (`presets_*`), the scenes (`mix_snapshot_*`), `routing_set_send_level`, undo, redo, save | yes |
| `signal_chain` | replacing, renaming and resetting a block, its algorithm, state, key and asset, macros, `effects_move_block_to_chain`, analysis, module and layer presets | no: `tools {sets: ["signal_chain"]}` adds it |
| `signal_layers` | layers, modules, mix phases, layer sends and trigger | no |
| `signal_routing` | all of `routing` (adding a send, its route, pan, mono, polarity, mute) | no |
| `signal_automation` | `automation` (envelopes and their points) | no |
| `setlist`, `transport`, `session`, `listen` | the rest of each; `listen` measures levels | no |

Never offered: the lights', the mixer's, editing's, MIDI's, comping's, the
chart's and the window's sets (and Studio's own list doesn't grow by
Signal's: `signal*` sets are left out of `studio mcp`). `run` still reaches
any action by name, and `actions` searches them all.

**Sizes** (`tools/list`, in characters; a client holds about 150,000).
Studio's `core` + `lighting` is 146,000 and its full list over 170,000;
Signal's start list is 66,052 (40 tools; `effects_add_block` alone is 11,400
for its `Block` schema, `effects_replace_chain` 18,900); each set asked for
beside it stays under 150,000 (`signal_chain` 111,764, `signal_layers`
121,938, `signal_routing` 76,491, `signal_automation` 133,266). Held by
`studio-mcp`'s `signal_offers_the_rig_alone_and_its_start_list_fits_a_client`
(start list under 70,000) and
`each_set_signal_offers_on_request_fits_a_client_beside_the_start_list`.

## Conventions an agent needs

- A chain belongs to an **owner**: `{track: <id>}`, `master`, `{input: <id>}`,
  `{item: <id>}` or `monitoring`. A plain chain is one layer, `Main`.
- A **block's id** is a decimal number as text (`"90001"`) and is unique in
  the whole project; the engine refuses another's.
- A block's **kind** is `{signal: "<name>"}` (one of Signal's own: reverb,
  delay, eq, comp, gate, limiter, saturation, modulation, pitch, unison,
  transient, mic-modeling, drum-trigger, nam, amp-sim, synth, sampler) or
  `{plugin: {format, id, name}}`. **A name that isn't one of Signal's own is
  taken without a refusal**, and so is a parameter its processor lacks: the
  check-a-rig job reads for them.
- A preset's id is text, a **scene's** (a mix snapshot's) a number.
- `studio_use_song {song: "<title>"}` points every later call at a song,
  open or not (as in Ignition); the engine's `run_on` does it.

## The jobs (each a prompt)

| Prompt | The calls, in order |
|---|---|
| `build-a-rig {song, track, rig}` | `studio_use_song` → `read_get_project`, `effects_read_list_chains` → `effects_add_block` per block (a batch) → `effects_set_block_parameter`, `_set_block_wet`, `_bypass_block`, macros → `effects_read_get_chain` → `project_file_save_session` |
| `make-a-preset {song, from, name, onto}` | `effects_read_get_chain` → `presets_save_chain_preset` (or `_block_`, `_layer_`, `_module_`) → `presets_load_chain_preset` (answers the chain), `effects_replace_chain` with it (block ids renumbered) on another track → `presets_rename_preset`, `presets_delete_preset` → save |
| `program-song-changes {song, changes}` | `read_get_chart` (the sections) → per section: set the chains, `mix_snapshot_take_snapshot {id, name: <section>}` → `mix_snapshot_recall_snapshot` to read each back, `_update_snapshot`, `_rename_snapshot` → (`signal_chain`: `automation_*` for a change at a bar) → save |
| `check-a-rig {song}` | `effects_read_list_chains` → per block: kinds that don't exist, plug-ins that may be missing, blocks off → `read_get_project`'s sends followed to an output → `effects_read_get_block_analysis`, `listen_measure_mix` for levels → a report, no changes |

## Proved on a recital song (2026-12-11)

`apps/signal/tests/mcp.rs` runs each job over stdio against a copy of a real
recital song's session text (the vault's Fire, 177 tracks, 59 sends, read
only; the repo's copy of another recital song stands in when the vault isn't
on the machine), made into a library under `target/tmp` and served by
`signal mcp --library`, which starts a headless Signal of its own on it and
stops it when the server ends. The vault is never written; the children's
home, data and runtime folders are the test's own. All six tests, 2.8 s.

- **build-a-rig**: an EQ, a compressor and a reverb added to a track as one
  batch, their settings and bypass read back; an id that isn't a number and a
  track that isn't there refused with what to read; a block id another chain
  has refused; a move undone; saved; a fresh server finds the rig and its
  values.
- **make-a-preset**: a chain saved as a preset, a block saved alone, the
  chain loaded and put on another track with `effects_replace_chain` (same
  kinds, same order, same value), a preset renamed, deleted, one that isn't
  there refused.
- **program-song-changes**: the song's sections read from its chart, a scene
  per section, recalled by number in any order, updated, renamed, saved; a
  fresh server finds them and recalls them.
- **check-a-rig**: a kind nobody made (`flanger-9000`), a ghost plug-in and a
  bypassed block found from the chains alone (none was refused when added); a
  plug-in marked unloaded; every send reaching a track there is; one send's
  level changed and read back.
- **attach**: with only a Studio running, `signal mcp` refuses and names it;
  `--start` starts a headless Signal; with a newer Studio beside it, the next
  `signal mcp` attaches to the Signal (process named on stderr).

## Known gaps

- **The Signal window serves no socket.** `signal mcp` reaches a headless
  Signal (`--start`, `--library`) or another process that serves a `Signal`
  card; the running window's own state (the loaded profile, the patch playing,
  the switches) is not reachable. That needs the profile, its stacks and
  patches (`signal-performance`) as actions in the table, and a host in
  `signal-assembly`: a change of the shared action table, not of this server.
- **Patch changes per song and section** (`patch-change`) are not actions;
  scenes (mix snapshots) and automation stand in for them.
- **`presets_load_*` puts nothing anywhere**: it answers the preset's chain
  (it is listed as changing). `effects_replace_chain` with the answer, its
  block ids renumbered, is how a preset gets onto a track; the block ids a
  loaded chain carries repeat the first chain's, and `effects_add_block`
  refuses an id any chain has.
- **Missing plug-ins** can't be told from the engine: `plugin_query.*` isn't
  served by a headless engine, so check-a-rig flags every `plugin` block not
  marked unloaded as one to look at.
- **Unknown kinds and parameters aren't refused** by `effects.add_block` and
  `effects.set_block_parameter`; the check is the agent's.
- **A refusal of a missing layer** reaches an attached client as the class
  `no_such_layer` (the engine's `SignalError` flattened where the wire's
  `EffectsError` doesn't expect it: "a refusal that doesn't read"), not as
  words.
- **Levels**: `listen_measure_mix` needs the song's audio; a library copied
  without its media measures silence, so levels are the blocks' own analysis.
- **Build**: the `agent` feature (default) links Studio's library with its
  window feature (it doesn't build without), like Ignition and Session do
  until each has its own crates. The phone's and the web's builds of Signal
  should leave it out (`--no-default-features`); `scripts/bundle/ios.sh`
  doesn't pass that yet.
- **Layout**: `cargo xtask layout` is red on this branch's base (510
  problems); this adds `signal-app → studio` (the edge Ignition and Session
  have) and `signal-app` to the recompile sets of `studio` and `studio-mcp`.
  Not recorded: only the integrator records.
