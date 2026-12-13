# Effects: what the wiring needs (integrator)

The effect library is files (`light-effect-library/library/*.luau`, and a
user folder over them). These are the shared-file changes that make its
actions reachable with `studio do` and its user effects playable. Nothing
here was edited from `rw/fx-library`.

## 1. The actions table (`features/control/actions/actions`)

`Cargo.toml`: `effect-library.workspace = true`. In the table at the
bottom of `src/lib.rs`:

```rust
    EffectLibrary("effect_library", effect_library::EffectLibraryAction, effect_library::EffectLibraryAction) {
        ListEffectFiles "list_effect_files" Reads,
        ReadEffectFile "read_effect_file" Reads,
        CreateEffectFile "create_effect_file" Changes,
        UpdateEffectFile "update_effect_file" Changes,
        ListMatricksPresets "list_matricks_presets" Reads,
        ReadMatricksPreset "read_matricks_preset" Reads,
        CreateMatricksPreset "create_matricks_preset" Changes,
        UpdateMatricksPreset "update_matricks_preset" Changes,
    }
```

(Every name is unused elsewhere; `list_effects` is plugin_query's.) A
refusal arm beside `LightSafety(light_safety::SafetyError)`:
`EffectLibrary(effect_library::EffectLibraryError)`, and its name
`"effect_library"` in the refusal names list. The writes change files in the
user's library folder, not the project: no undo step.

## 2. The engine (`apps/studio/engine-assembly`)

- `Cargo.toml`: `effect-library.workspace = true`, `effect-library-folder.workspace = true`.
- Hold one `effect_library_folder::FolderLibrary::new(<studio data>/lighting/effects)`
  (wrapped in `architect::Traced` in the assembly), and in
  `parts/lighting.rs`'s `run_lighting`:

```rust
            Action::EffectLibrary(asked) => {
                use effect_library::EffectLibrary as _;
                self.effect_library.execute(asked).map(|a| answer(serde_json::to_value(a))).map_err(Refusal::EffectLibrary)
            }
```

  and `Action::EffectLibrary(_)` added to the lighting group in `Engine::run`'s match.
- So user effects play: where the show is played (`show_cook::Stage::show`,
  the profile's `effects`/`bundles`), read the library's
  `FolderLibrary::with(|l| l.recipes())`, `l.bundles()` and `l.trick_presets()`
  after `FolderLibrary::poll()` on the control side (a frame tick is fine:
  it only stats the folder), instead of `light_effect_library::shipped::*`.
  Per-frame effects (`phaser`, `frame`) play through `Library::frame`.

## 3. `layout-budget.txt`

Drop `light-effects` (deleted); record `light-effect-library` (16, as
`light-effects` was 15: the one more is its frame test's dev-dependency on
`show-cook` and `light-fixture`, which the golden needs for a placed
venue), `effect-library` (2), `effect-library-conformance` (1),
`effect-library-folder` (0).
