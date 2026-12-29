# studio-engine

**Platform assembly (the native engine), not a process.** Current. The process and its command line are `apps/studio/engine`. Used by `apps/studio/engine`, `apps/studio`, `apps/ignition` and `apps/studio-web/engine-assembly`.

The engine: the song's graph, its device, and every action the front ends send (`Engine::run`).

## Where does X go

- **A new action of a contract**: its arm in that part's `run_<part>` (`src/parts/<part>.rs`); a new contract gets its routing line in `Engine::run` (`src/lib.rs`) and a part.
- **An engine method**: the `impl Engine` block of its part in `src/parts/` (one module per part: `project`, `transport`, `hosting` (effects, signal, plug-ins), `by_hand` (an instrument played from its window), `recording`, `video`, `render` (renders, listens, jobs), `media`, `health` (readings, meters), `midi` (ports, devices, surfaces), `devices` (audio device, settings), `lighting`, `registered` (the features an app registers: `engine-part`), `setlists` (set player, library, accounts, rooms), `session` (sessions, presence, files), `import_export`, `template`, `recolour`).
- **A part's own types and helpers**: in its part's file; re-imported in `src/lib.rs` (`pub use` when public) so their paths don't change.
- **The live graph's state and how the project becomes nodes**: `src/parts/mix.rs` (`Mix::follow`, `make`, `wire`).
- **Building the engine** (`Config`, `start`, `start_shared`): `src/lib.rs`, which keeps the `Engine` type, the public surface and the wiring, and nothing else.
- **A part's fields**: on `Engine` (`src/lib.rs`): the parts are its child modules and see them as they are.
- **Effects made, automation, meters, taps, mixdown copies, peaks**: their existing modules in `src/` (`effects.rs`, `automate.rs`, `meters.rs`, `taps.rs`, `mixdown.rs`, `peaks.rs`).
- **Preparing by the golden template, the guide, colours by name**: not the engine's. They're the `song-template` service (`golden-prepare` implements it over the engine's `project` and `media`), held by the apps that prepare songs.
- **A request from outside the app** (an agent, the command line, HTTP), refused for an effect or parameter nobody has, then run: `src/parts/outside.rs`.
- **What some actions would do, without doing it** (`preview.preview_actions`): `src/parts/preview.rs`, and what a step touched, found by comparing the document before and after, `src/parts/preview/diff.rs`.
- **Tests**: `tests/<part or feature>.rs`; old Studio's ported suites keep their `old_` names.
