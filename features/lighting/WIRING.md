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
