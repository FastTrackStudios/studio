# Lighting: what the wiring needs

For the worker who owns storage (`features/project/document/**`) and the
action table (`features/control/actions`). Everything below is new state or
new actions in the lighting contracts (`fixture`, `patch`, `show`,
`dmx-out`), which the lighting worker owns and has built and tested up to the
line where your files start. Nothing here is wired yet; until it is, the
state lives in the contracts and in a `ProjectState` built in memory, but
doesn't survive storage, the `.session` text or `Engine::run`.

## 1. The profile and the venue's bindings in the project

Why: the engine played a show against an empty profile, so effects, looks,
bundles and named tricks a show names, and the venue's role bindings (`Key`
is the front wash here), didn't play inside the engine. They are now state:

| State | Where | Type | Saved before it |
|---|---|---|---|
| The profile's playable part and the venue's palettes | `show::ShowDocument::library` | `show::Library` (`effects`, `bundles`, `looks`, `tricks`: name → `Json`; `colours`: `Vec<Json>`; `palettes`: `Option<Json>`; `name`) | `#[serde(default)]`: loads empty, plays as before |
| What the venue binds each role to | `patch::Patch::bindings()` | `patch::Bindings` (`roles`: name → `Selection`; `focus`, `areas`, `canvases`: name → name) | `#[serde(default)]`: loads empty |

Each entry is kept as the profile file holds it (`Json`), as cues already
keep carried recipes; `light_show::contract::{library_from_contract,
library_to_contract, bindings_from_contract, bindings_to_contract}` read and
write them, and `show_cook::Stage::from_project(patch, fixtures, show)` (what
the engine already calls) plays them. Tested in
`features/lighting/shows/show-cook/tests/project.rs`: Norco and the shipped
profile imported as a project (`show_cook::stage::venue_project`) play Bye
Bye Bye frame for frame as the venue-based stage does; a show and patch
saved before this load with none.

### The two actions to add (one commit with the `project` change below)

In `features/lighting/shows/show/src/lib.rs`, `ShowAction`:

```rust
/// Carry the profile's playable part (and the venue's palettes) in the
/// show: what it names, from now on, wherever it's opened. Refused when an
/// entry has no name.
SetLibrary { library: Library },
```

and in `ShowDocument::apply`:

```rust
ShowAction::SetLibrary { library } => return self.set_library(library),
```

In `features/lighting/patch/patch/src/lib.rs`, `PatchAction`:

```rust
/// Bind the profile's roles to this venue's fixtures (its whole binding,
/// as its `profile.json` has it). Refused when a role has no name.
SetBindings { bindings: Bindings },
```

and in `Patch::apply`:

```rust
PatchAction::SetBindings { bindings } => return self.set_bindings(bindings),
```

The rules and refusals are already there (`ShowDocument::set_library` →
`ShowError::UnnamedInLibrary`; `Patch::set_bindings` →
`PatchError::UnnamedRole`), tested. The variants aren't, only because
`features/project/document/project/src/lib.rs` matches every variant for its
undo names and would stop compiling: add there, in the same commit,

```rust
ShowAction::SetLibrary { .. } => "Show library",
PatchAction::SetBindings { .. } => "Role bindings",
```

### Storage (`loro-project`)

- **The show's library**: one record per entry, so two people adding two
  effects both keep theirs: keys `show-library/effects/<name>`,
  `.../bundles/<name>`, `.../looks/<name>`, `.../tricks/<name>` holding the
  `Json` string; `show-library/colours` as a movable list of `Json`;
  `show-library/palettes` and `show-library/name` as records of one. Read
  back: `ShowDocument::from_lists(..)` then `.set_library(&library)` (stored
  data was checked when it was stored; on a refusal keep the show without it).
- **The patch's bindings**: one record per role, keys
  `patch-bindings/roles/<role>` (the `Selection` as JSON),
  `patch-bindings/focus/<role>`, `.../areas/<role>`, `.../canvases/<role>`.
  Read back: `Patch::from_parts(..)` then `.set_bindings(&bindings)`.
- `project-conformance`: one test each that `SetLibrary` and `SetBindings`
  are stored and undone.

### The `.session` text (`session-text`)

- Write: `show-library <json of show::Library>` (omitted when
  `Library::is_empty()`), and `patch-bindings <json of patch::Bindings>`
  (omitted when `Bindings::is_empty()`). Both deterministic: their maps are
  `BTreeMap`s.
- Read/diff: a changed line is one action, `ShowAction::SetLibrary` or
  `PatchAction::SetBindings`, with the whole value.
- The writer takes `ShowDocument` and `Patch` apart with no `..`: `library`
  is a public field; the bindings are `patch.bindings()` (the field is
  private, as `fixtures`, `groups` and `focus_points` are).

### The action table (`actions`)

| Name | Contract action | Needs |
|---|---|---|
| `show.set_library` | `ShowAction::SetLibrary` | edit |
| `patch.set_bindings` | `PatchAction::SetBindings` | edit |

Coverage (`coverage.tsv`): the old engine had no action for either (the
profile and venue were files the runtime read); new, not a coverage row.

### Opening a venue

`show_cook::stage::venue_project(venue_dir, profile_file, fixture_documents)`
returns the fixture types (`FixtureLibrary`, each resolved from its document
by `light_fixture::FixtureType::resolved`), the patch (types and modes by
the room's spacing, addresses and mirrors, placements, labels, gels, tags,
groups, bindings) and the show's library. As actions: `FixtureAction::AddType`
per type, `PatchAction::AddFixture` + `SetAddresses`/`SetPlacement`/... per
fixture, `AddFixtureGroup` per group, then `SetBindings` and `SetLibrary`.
Not carried: a fixture patched lamp by lamp (`cell` in the venue's records;
Room 138's towers), which the `patch` contract can't say yet
(`VenueProject::not_carried` lists them).

## 2. Output patching as actions (`dmx-out`)

Why: the engine sends the lighting outlet's universes to a DMX output
(`Engine::dmx_out`, `Engine::set_dmx_out`), but a front end can't reach it
by name: `Engine::run` takes an `actions::Request`, which parses into
`actions::Action`, and that has no DMX output variant. `Engine::run` can't
route them until the table has them, so nothing is routed yet.

### The table lines (`features/control/actions/actions/src/lib.rs`)

In the table macro, beside `AudioOutput`:

```rust
DmxOutput("dmx_output", dmx_out::OutputAction, dmx_out::OutputAction) {
    AddOutput "add_output" Changes,
    ReplaceOutput "replace_output" Changes,
    RemoveOutput "remove_output" Changes,
    SetUniverseEnabled "set_universe_enabled" Changes,
    SetEnabled "set_enabled" Changes,
}
DmxOutputRead("dmx_output_read", dmx_out::OutputRead, dmx_out::OutputRead) {
    ListOutputs "list_outputs" Reads,
    OutputStatus "output_status" Reads,
}
```

| Name | What it does |
|---|---|
| `dmx_output.add_output` | patch a universe to an output (sACN, Art-Net or both, with its rate) |
| `dmx_output.replace_output` | change how a universe goes out |
| `dmx_output.remove_output` | unpatch a universe |
| `dmx_output.set_universe_enabled` | one universe on or off |
| `dmx_output.set_enabled` | all output on or off (blackout at the wire) |
| `dmx_output_read.list_outputs` | every universe that goes out, how, and whether output is on |
| `dmx_output_read.output_status` | what each universe last did on the wire |

Refusals are `dmx_out::OutputError` (its own contract's, as the others name
theirs): a bad universe, a rate DMX can't carry, a universe taken or not
there, two of one protocol, a bad sACN priority or Art-Net port address.
`dmx_out::OutputRead`'s names are pinned by a test in `dmx-out`
(`reads_are_named_as_the_action_table_names_them`). Coverage: the old
engine's 290 actions have none for this (the old sender was configured from
the venue's files); new, not a coverage row.

### `Engine::run` (`apps/studio-engine`), once the table has them

```rust
Action::DmxOutput(action) => match self.dmx_out() {
    Some(out) => out.execute(action.clone()).map(|()| None).map_err(Refusal::from),
    None => Err(Refusal::Action(ActionError::NotServed { name: action.name().to_string() })),
},
Action::DmxOutputRead(read) => match (self.dmx_out(), read) {
    (Some(out), dmx_out::OutputRead::ListOutputs) => Ok(answer(serde_json::to_value(out.outputs()))),
    (Some(out), dmx_out::OutputRead::OutputStatus) => Ok(answer(serde_json::to_value(out.status()))),
    (None, _) => Err(Refusal::Action(ActionError::NotServed { name: action.name().to_string() })),
},
```

(`From<dmx_out::OutputError> for actions::Refusal` goes with the table, as
the other contracts' errors do; `OutputStatus` needs `Serialize`, which it
has.) With no output configured (`Config::dmx` is `Off` and nothing was
set), the actions are refused as not served, by name.

## 3. Busking and sound input, now that lighting is live

The show is evaluated each DMX frame on the lighting tick
(`show_cook::tick`), from what plays now. Hand takes already work this
way: a command is done on the control side's copy of the hand's player
and swapped in before the next frame (`show_engine::ShowControl`). What
the two remaining live inputs need:

- **Busking** (faders, flash and swop buttons, a tap tempo, a grand
  master): each is a value the tick reads every frame, not a build. Add a
  small lock-free state the control side writes and the tick reads
  (`show_cook::tick::Shared` is the pattern: atomics, or a ring of
  messages for a press), and have `Lights::evaluate` apply it: a fader as
  a playback master (`light_playback::Playbacks::set_master`), a flash as a
  playback entry with its own player held by a press, the tap tempo as the
  `Tap` speed master (`SpeedMasters`), the grand master scaling dimmers
  before encoding. Actions: one table group (`busk.set_fader`,
  `busk.flash`, `busk.tap`, `busk.grand_master`) routed by `Engine::run`
  to the show engine's control. Nothing needs rebuilding, so a fader moves
  the lights in the next frame (25 ms at 40 Hz).
- **Sound input** (beat, level, onsets driving cues' `sound` triggers and
  effects' speed): the graph routes audio to the player's `sound` port
  (`show_player::SOUND`, declared and not fed). The processor turns each
  block into a few numbers (level, onset, beat phase) and hands them to
  the tick with the playhead (`show_cook::tick::Where` grows the fields);
  the tick passes them to `Lights::evaluate`, where
  `CuePlayer::pending_sound_trig` and the trigger bus fire on an onset and
  a `Sound` speed master follows the beat. Analysis stays on the audio
  thread and is allocation-free; the graph change is `project-graph`'s
  (connect a chosen track's audio to every lighting player's `sound`).
