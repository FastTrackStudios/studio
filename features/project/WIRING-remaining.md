# Wiring the remaining contracts (from `rw/remaining-contracts`)

**Wired on `rw/wire-remaining`.** Kept below as the record of what was asked. Where the wiring differs:

- **Document state** (in `project`, `loro-project`, the `.session` text and the table): track marks, points of interest, mix variants, comp holds (`project::CompHoldsAction {group, action}`), the song's key, the chart, vocal levelers, automation items, render-live tracks. The `.session` sections are each value's serde form (`track-regions`, `track-markers`, `points-of-interest`, `mix-variants`, `comp-holds`, `key-changes`, `chart`, `levelers`, `automation-pools`, `automation-items`, `live-tracks`), as edit groups and lighting are, not the hand syntaxes proposed here: complete by construction, and a typo'd key is refused.
- **Mix variants**: every action is an ordinary undo step (a switch included); the store has no "change without an undo step" yet. An audition in progress is not written in the text and an import leaves it running. `head` after a keep is left alone.
- **The chart** is a value of the song in `loro-project`, not a Loro text: two people typing in it at once keep the later whole.
- **`change_song_key`** pitches the pitched tracks' items in the same step; the chart is not transposed with it (that needs chord-chart's `transpose_source`, a library the `project` contract can't use: the engine's to compose).
- **Vocal leveling** doesn't yet write the leveler's curves onto the item's volume envelope; a leveler with no leveled item has no action that makes it alone.
- **Services, view and device state, in the table only, not stored** (the engine answers each "not served" until its service is built): `transport_preferences`, `room`, `listen`, `streaming`, `plugin_query`, `workspace`, `dock`, `windows`, `arrangement`, `comp_analysis` (`{group, …}`), `project_history`, `project_history_read`, `project_file`, `project_file_read`, `jobs`, `render_ahead`, `audio_output`, `mix_read`, and the reads `get_rooms`, `get_chart`, `get_chart_at`, `get_performance`, `get_audio_health`, `resolve_span` (`ReadAction` is no longer `Copy`). `recorder` (one `RecorderAction`, with `toggle_recording`) needs editing, as proposed here.
- **Batch and watch** were a proposal for `actions`; not done here.

This branch added contracts and their tests only. Nothing here is wired into `project`, `loro-project`, `session-text`, `apps/studio/engine-assembly` or the `actions` table: those belong to `rw/wire-remaining`. This page says exactly what each needs. The proposed coverage judgments are in `reference/6985ad98f/coverage-proposed.tsv` (157 rows, one per old row this branch owned).

## Rules every section follows

- **Existing contracts were extended with new types only.** No variant was added to an existing action enum and no field to an existing struct, because `actions` matches every enum exhaustively and `project-document` builds structs without `..`. Each extension is its own state type and its own `XAction` enum with `apply`, so it becomes **its own row in the actions table** (e.g. `TrackMarks("track_marks", marker::TrackMarkAction, …)`), not new lines under the existing contract.
- **Bare action names were checked unique** against the catalog at `740348db8` (289 actions) and across this branch (121 new names). Contract keys avoid the taken ones: `project_history` because `history` is `project::HistoryAction`.
- **Proposed reads** that `actions`' `ReadAction` needs: `read.get_rooms`, `read.get_chart`, `read.get_chart_at`, `read.get_audio_health`, `read.get_performance`, `read.resolve_span`. `ReadAction` is `Copy` today; `resolve_span` holds a `String`.
- **`layout-budget.txt`** needs `cargo xtask layout --record` for the 19 new crates, plus the counts that went up because new contracts depend on existing ones. Mainly:
  - `track` 52→58: `marker`, `render`, `render-ahead` and `vocal-leveling` take `TrackId`.
  - `render` 16→18, from `render-conformance` and `render-fake`.
  - `marker` 19→21, through `render`'s new conformance and fake crates.
  - `comping` 45→48, `item` 44→46, and others by 1–2, from `mix-variants`, `vocal-leveling` and `comping-dsp`.


## Group: (marker, transport, recording, carrier, room; the batch/watch proposal)

Nothing below is wired. Every new action enum is separate from the contract's existing one, so the existing exhaustive matches still compile; each needs a new contract entry in the actions table.

## marker: track marks (`marker::TrackMarks`, `TrackMarkAction`, `TrackMarkError`)

- **State**: document state. `project::ProjectState` gets `track_marks: marker::TrackMarks` (each track's own regions and markers, keyed by `TrackId`, with ids unique across all of them). It is undone with the rest. When a track is removed, drop its marks with `TrackMarks::without_track(id)` in the same step: no orphans.
- **Storage** (`loro-project`): a map `track_marks` → track id → `{regions: list, markers: list}`, each element keyed by its `MarkId`. Read back with `TrackMarks::from_parts` (which drops repeats and non-finite places, swaps backwards regions, and sorts).
- **`.session`**: a `[track-marks]` section, one line for each:
  `region <track> <id> <start> <end> <kind>[ <division>] origin=<manual|proposed|approved|rejected> note="…"` (kind is `grid`, `no_quantize`, `fill` or `note`; a grid always has a division, a fill may)
  `marker <track> <id> <at> "<name>"`
  An import makes one `add_track_region` or `add_track_marker` per line; a text edit of one field makes that field's `set_track_region_*` action.
- **Actions table** (contract `"track_marks"`, add to `needs_const`'s edit list):
  ```
  TrackMarks("track_marks", marker::TrackMarkAction, marker::TrackMarkAction) {
      AddTrackMarker "add_track_marker" Changes,
      SetTrackMarkers "set_track_markers" Changes,
      AddTrackRegion "add_track_region" Changes,
      SetTrackRegionBounds "set_track_region_bounds" Changes,
      SetTrackRegionKind "set_track_region_kind" Changes,
      SetTrackRegionNote "set_track_region_note" Changes,
      SetTrackRegionOrigin "set_track_region_origin" Changes,
      RemoveTrackMarks "remove_track_marks" Changes,
  }
  ```
  `Refusal::TrackMarks(marker::TrackMarkError)`.
- **Deps**: `marker` now depends on `track` (for `TrackId`). `track`'s recompile count goes up by 1 (marker); every crate that depends on marker already depended on track.

## marker: points of interest (`marker::PointsOfInterest`, `PointOfInterestAction`, `PointOfInterestError`)

- **State**: document state, `project::ProjectState.points_of_interest: marker::PointsOfInterest`. **Which point was stepped to last** (old `current`) is one device's view state, not the document's: it lives with the device's view (the `workspace` or `timeline` presence, beside the edit cursor) and is never synced as document state.
- **Storage**: a list `points_of_interest` keyed by `MarkId`: `{at, note, done}`. Read back with `PointsOfInterest::from_parts`.
- **`.session`**: a `[points-of-interest]` section, one line each: `point <id> <at> done=<true|false> "<note>"`. Each line imports as one `add_point_of_interest`.
- **Actions table** (contract `"points_of_interest"`, edit permission):
  ```
  PointsOfInterest("points_of_interest", marker::PointOfInterestAction, marker::PointOfInterestAction) {
      AddPointOfInterest "add_point_of_interest" Changes,
      MovePointOfInterest "move_point_of_interest" Changes,
      SetPointOfInterestNote "set_point_of_interest_note" Changes,
      SetPointOfInterestDone "set_point_of_interest_done" Changes,
      RemovePointsOfInterest "remove_points_of_interest" Changes,
      RemoveDonePointsOfInterest "remove_done_points_of_interest" Changes,
  }
  ```
- Old `POI_STEP` is `PointsOfInterest::step_from(cursor, forward, open)` followed by `timeline.set_edit_cursor` (the view frames that bar); no action of its own.

## transport: stop behaviour (`transport::TransportPreferences`, `TransportPreferenceAction`)

- **State**: **this device's preference**, not document state. It is never saved in the project and never synced; old Studio kept it in `<data>/Session/stop-behaviour.txt`. It lives in the engine's (or window's) device settings, beside the key bindings' active profile.
- The transport's `Stop` rule is unchanged. The engine keeps `started: Option<f64>` with `transport::play_started(started, &action, here, playing)` on every transport action it applies. After a `Stop` it applies `transport::after_stop(prefs.stop, started)` (a `seek`) in the same step.
- **Actions table** (contract `"transport_preferences"`, no permission: it's one's own):
  ```
  TransportPreferences("transport_preferences", transport::TransportPreferenceAction, transport::TransportPreferenceAction) {
      SetStopBehaviour "set_stop_behaviour" Changes,
  }
  ```
  `apply` refuses nothing (it returns `TransportPreferences`, not a `Result`): the engine wraps it in `Ok`.

## recording: start and stop (`recording::Recorder`, `RecorderAction`)

- **State**: the engine's. A recording in progress (`Recorder::Recording { recording: InProgress }`) is never saved or synced. On `stop_recording` the engine turns `Finished::takes(...)` into item actions (`Take::add_item`) and comping actions (`Take::place`), all as one undo step authored by whoever stopped.
- The engine calls `Recorder::apply(&action, RecorderContext { settings, armed, at, measure_seconds })`, where `armed` comes from the mixer's strips. On `Started(start)` it seeks to `start.play_from` and plays.
- **Actions table** (contract `"recorder"`, `needs_const` → `Permission::Edit`, because it leaves takes in the document):
  ```
  Recorder("recorder", recording::RecorderAction, recording::RecorderAction) {
      StartRecording "start_recording" Changes,
      StopRecording "stop_recording" Changes,
  }
  ```
  Refusals are the existing `recording::RecordingError` (`AlreadyRecording`, `NothingArmed`, `PunchPassed`, `NotRecording`).

## carrier: connection status (`carrier::ConnectionStatus`)

- **State**: this device's, not saved, not synced. The engine holds one `ConnectionStatus` next to its `Connection`: `status.after(&action)` on each connection action (keeping a refusal as `last_error`), and `status.on(&event)` on each carrier event.
- **Read**: `read.get_session` should answer with `{session, connection: ConnectionStatus, locked: sync::Hold.locked}`. That is old `SESSION_TOGETHER` (its `notices` are the setlist's). There are no new actions.

## room (new crate `features/session/rooms/room`)

- **State**: neither the project document nor the session. A `room::Room` is a file in the organization's Rooms folder (on Drive; `ROOMS_DIR` or `~/Drive/Studio/Rooms` in old Studio): a `room-store` impl reads and writes `Rooms` with `Rooms::apply`. The leader's **pass** is written only by the store into that file; it is in no value here. `room::RoomDoc` is the live room's shared doc (synced while live, gone after), written only by the leader.
- **`.session`**: none (not project state).
- **Actions table** (contract `"room"`; `needs_const` → `None`: whether someone may make or lead an organization's room is the store's check against the org's members, and `LoadIntoRoom` is checked by `endpoint` being the leader's):
  ```
  Room("room", room::RoomAction, room::RoomAction) {
      CreateRoom "create_room" Changes,
      LeadRoom "lead_room" Changes,
      StopLeadingRoom "stop_leading_room" Changes,
      LoadIntoRoom "load_into_room" Changes,
      GuestCame "guest_came" Changes,
  }
  ```
  `Refusal::Room(room::RoomError)`. Leading also does `connection.share`, and the leader joins the session as `Role::Leader`. Joining by link is `connection.connect` with `room::link_of(id)` as the invite.
- **Reads**: old `ROOM` and `ROOMS` need a read action in `actions`'s `ReadAction`, for example `GetRooms "get_rooms" Reads` → `room::Rooms` (filtered by `org`), and the live room's `RoomDoc` plus `read.get_session` for who is here.
- **Deps**: `actions` gets `room.workspace = true`.

## actions: batch and watch (proposal only; `features/control/actions` belongs to another worker)

Proposed in `actions` (`features/control/actions/actions/src/lib.rs`), beside `Request`:

```rust
/// Several actions as one call and **one undo step**, all or nothing: each
/// is checked against the state the ones before it leave, and if any is
/// refused, none is applied and the answer names the step that was.
#[derive(Debug, Clone, PartialEq)]
pub struct Batch {
    pub by: Author,
    /// At most `MAX_BATCH` (64, old Studio's limit).
    pub actions: Vec<Action>,
    /// The undo step's name (old `Agent: <name>`; default "batch").
    pub label: Option<String>,
    /// Run only if the document is still at this revision (old `if_revision`).
    pub if_revision: Option<u64>,
}
pub const MAX_BATCH: usize = 64;

#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum BatchError {
    #[error("a batch holds at most {MAX_BATCH} actions, not {count}")]
    TooMany { count: usize },
    #[error("a batch needs at least one action")]
    Empty,
    #[error("the document moved on from revision {expected} to {now}")]
    Stale { expected: u64, now: u64 },
    #[error("step {step} was refused: {why}")]
    Refused { step: usize, why: Refusal },
}

/// What happened since a point: the watch's answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Happened {
    /// Pass back as `since` to keep following.
    pub next: u64,
    /// The actions applied since, in order, each with who and its name.
    pub actions: Vec<Applied>,
    /// Events were missed (restart, or the watcher fell behind): read the state again.
    pub lost: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Applied {
    pub revision: u64,
    pub by: Author,
    pub name: ActionName, // serialized "contract.action"
}
```

The rule is one pure function: `fn apply_batch(state, &Batch) -> Result<(State, Vec<Answer>), BatchError>`, which folds `apply` over `actions` and returns no new state on the first refusal. Watch is a service method on the engine (`fn watch(&self, since: Option<u64>) -> architect::Subscription<Happened>`); waiting belongs to the subscription, not to a `wait_ms` argument.

Two differences from old Studio, on purpose:
1. Old `batch` was **not atomic**. Both descriptions say "nothing rolled back on a failure", yet studio-mcp also made the edits "ONE undo step". The result was a half-applied batch that undid as a single step. That looks like an accident of the process model (each step was a separate call to the engine), so I don't carry it.
2. Old `parallel: true` (read-only steps side by side) and `$ref` between steps (`{"$ref": "steps.0.figures.lufs"}`) are a scripting layer over MCP, not a document rule. They are left to the MCP front end.

## Listening (`render`: `ListenAction`, the `Listening` service), streaming (`media-streaming`), plug-in listing and reloading (`plugin-host`: `PluginQuery`, `Reloading`)

None of these is document state: nothing goes into `loro-project`, `project`'s action type or `session-text`, and `Action::project()` is `None` for all three contracts (as for `plugin_host` and `read` today). What each holds lives in the engine:

- **Listening**: the live taps (`render::LiveTaps`) and the listen cache (`render::ListenCache`) are the engine's runtime state, per engine, never saved or synced.
- **Streaming**: the quality (`StreamQuality`) is a per-device setting kept with the device's preferences (old Studio: `utils::prefs` key `stream-quality`), not the project; which songs stream is the set's (setlist worker).
- **Plug-in listing** is read from the project's chains (`fx_chain`) and the host; reloading changes instances, not the document (the chain still names the bundle).

### Action table (`features/control/actions/actions/src/lib.rs`)

Dependencies to add to `actions`: `render.workspace = true`, `media-streaming.workspace = true` (`plugin-host` is there already).

```rust
    Listen("listen", render::ListenAction, render::ListenAction) {
        Listen "listen" Reads,
        ListenHits "listen_hits" Reads,
        AlignMics "align_mics" Reads,
        MeasureMix "measure_mix" Reads,
        MeasureSections "measure_sections" Reads,
        RenderPoints "render_points" Reads,
        RenderMix "render_mix" Reads,
        OpenLiveTap "open_live_tap" Reads,
        CloseLiveTap "close_live_tap" Reads,
        ReadLiveTaps "read_live_taps" Reads,
        ReadListenCache "read_listen_cache" Reads,
        SetListenCacheLimit "set_listen_cache_limit" Reads,
        ForgetListenCache "forget_listen_cache" Reads,
        ReadTrackSamples "read_track_samples" Reads,
        ReadTrackPeaks "read_track_peaks" Reads,
    }
    Streaming("streaming", media_streaming::StreamingAction, media_streaming::StreamingAction) {
        ReadStreams "read_streams" Reads,
        ReadStreamQuality "read_stream_quality" Reads,
        SetStreamQuality "set_stream_quality" Changes,
        LoadMultitracks "load_multitracks" Changes,
        PrepareForSharing "prepare_for_sharing" Changes,
    }
    PluginQuery("plugin_query", plugin_host::PluginQuery, plugin_host::PluginQuery) {
        ListEffects "list_effects" Reads,
        ListEffectParameters "list_effect_parameters" Reads,
        ReloadPlugin "reload_plugin" Changes,
    }
```

Listening's "changes" (cache limit, taps) touch neither the song nor playback (old: read-only), hence `Reads`. `needs_const`: none for `listen` and `streaming` (what's one's own: this engine's analysis, this device's setting); `editing` for `plugin_query` (a reload swaps what everyone hears). `Refusal` gains `Listen(render::ListenError)`, `Streaming(media_streaming::StreamingError)` and `PluginQuery(plugin_host::ReloadError)` (with their `from_errors!` lines); `Action::project()` lists the three under `=> return None`.

### Engine (`apps/studio/engine-assembly`)

- `Engine::run` places `Action::Listen` on a `render::ListeningRef` (each request's `ListenAction::check` first), `Action::Streaming` on a `media_streaming::StreamingRef`, and `Action::PluginQuery`: `ListEffects` from the project's `fx_chain` slots joined with `PluginHost::parameters(..).len()`; `ListEffectParameters` by `PluginHost::parameters`, `value`, `value_text` into `plugin_host::ParameterListing::of`, kept by `plugin_host::keeps(filter, name)`; `ReloadPlugin` on a `plugin_host::ReloadingRef`.
- Each service wrapped in `architect::Traced` once, in the assembly.
- Implementations still to write (each runs its conformance suite): a listening engine (`render-engine`, from `engine-listen`) running `render_conformance::suite!`; a streaming implementation (`media-streaming-store`, from `engine-runtime/src/client/stream_*`) running `media_streaming_conformance::suite!`; the real plug-in host's `Reloading` (from `engine-mix/src/fx_actions.rs:1074` and `clap_fx::swap_instance`), which must then pass `plugin_host_conformance::suite!` (it now requires `PluginHost + Reloading`).
- The engine's OTLP span names: `Listening::*`, `Streaming::*`, `Reloading::reload` (Traced's defaults).

### Layout

`cargo xtask layout` now reports: `render` 16 → 18 and `marker` 19 → 21, `track` +2 (the new `render-conformance` and `render-fake` depend on `render`, `track`); new crates to record: `render-conformance` (1), `render-fake` (0), `media-streaming` (2), `media-streaming-conformance` (1), `media-streaming-fake` (0). Reason: the listening service's conformance suite and its fake.

## View: `workspace` (new) and `timeline::arrangement` (added)

Nothing here is document state: no `project`/`loro-project`/`session-text` change, no `.session` section, no undo.

### workspace (`features/ui/workspace/workspace`, new contract; root Cargo.toml line added by `cargo xtask new`)
- State and where it lives: `Workspace.mode`, phases, `arranging` = View (the window's signals); edge docks, docks hidden, screensets, `form` = Device (this machine's settings file, beside the screensets' layouts); the dock tree = Device (`dock_model::Dockspace` in the screensets' working copy); `WindowTarget` = the engine's View of its windows (memory, never saved).
- Actions table: three contracts, no permission (do not add to `needs_const`'s `edits`):
  - `Workspace("workspace", workspace::WorkspaceAction, workspace::WorkspaceAction)`: `SetMode "set_mode" Changes, SetPhase "set_phase" Changes, SetArranging "set_arranging" Changes, SetDocksHidden "set_docks_hidden" Changes, SetEdgeSize "set_edge_size" Changes, SetEdgeShown "set_edge_shown" Changes, SetFormClass "set_form_class" Changes, RecallScreenset "recall_screenset" Changes, SaveScreenset "save_screenset" Changes, SaveScreensetAs "save_screenset_as" Changes,`
  - `Dock("dock", workspace::DockAction, workspace::DockAction)`: `MovePanel "move_panel" Changes, AttachPanel "attach_panel" Changes, OpenPanel "open_panel" Changes, DuplicatePanel "duplicate_panel" Changes, ClosePanel "close_panel" Changes, ShowPanel "show_panel" Changes, MaximizePanel "maximize_panel" Changes, TogglePanelKind "toggle_panel_kind" Changes, SetStackChrome "set_stack_chrome" Changes, SetSplitShare "set_split_share" Changes, SetFloatBounds "set_float_bounds" Changes,`
  - `Windows("windows", workspace::WindowsAction, workspace::WindowsAction)`: `NoteWindow "note_window" Changes, TargetWindow "target_window" Changes,`
- `actions` Cargo.toml: `workspace.workspace = true`.
- `apps/studio/engine-assembly` `Engine::run`: add `Action::Workspace(_) | Action::Dock(_) | Action::Windows(_)` to the `NotServed` arm beside `Action::Timeline(_)` (held by a window or a device).
- `dock-model` (its owner): `impl From<workspace::DockAction> for DockIntent`; the host runs `DockAction::check` first and answers missing ids as `workspace::DockError::{NoPanel,NoStack,NoSplit,NoFloat}`.
- `layout-budget.txt`: record `workspace` (recompiles 0).

### timeline: `arrangement` module (new types only; `View`, `Timeline`, `TimelineAction` untouched)
- `Arrangement { item_style: ItemStyle, page: Option<Page> }`: `item_style` = Device (old `options::OUTLINED`, an app option); `page` = View (the window's). Not in the document.
- Actions table: `Arrangement("arrangement", timeline::ArrangementAction, timeline::ArrangementAction) { SetItemStyle "set_item_style" Changes, SetPage "set_page" Changes, }`, no permission; engine: `NotServed` arm with `Action::Timeline(_)`.
- `SESSION_PAGE` = the caller runs `timeline::arrangement::frame_page` (bars from the tempo map, last bar from the song's end marker, tracks from the template's visibility group), then `arrangement.set_page`, then (stopped) `timeline.set_edit_cursor` to the page's start.
- `SESSION_SPAN` (read): proposed `read.resolve_span { ask: timeline::SpanAsk, tracks: Vec<String> }` (Reads), answered by `timeline::arrangement::resolve_span(ask, tempo map's bar start, regions)` plus track resolution. Note `read::ReadAction` is `Copy` today; `SpanAsk` holds a `String`, so it drops `Copy` (or the read takes a section index instead).

## Group: (mix-variants, compare_mixes, comping holds and analysis, comping-dsp)

Nothing below is wired. Each new action enum is separate from its crate's existing one, so the existing exhaustive matches still compile; each needs its own contract entry in the actions table.

## mix-variants (`features/project/mix-snapshots/mix-variants`, new contract)

- **State**: document state, `project::ProjectState.mix_variants: mix_variants::MixVariants` (groups in order, each with its variants' mixes, the active group). Old Studio kept it with the song (`fts.mix` ext section: `variant_groups`, `variants_active`, `variants:<group>`, `variant:<group>/<name>`, `variants_base:<group>`).
- **Undo**: none of the actions is an undo step except a keep, and that only for its mix. `MixVariants::apply(action, mix, &snapshots)` gives an `Outcome`:
  - `variants`: stored, but **not as an undo step** (old: "Not an undo step" on every action but keep). `session-history` needs to store a change without recording it, or the variants live in a part of the document undo doesn't cover.
  - `silent: Recall`: mixer/routing/fx changes run on the live mix **without an undo step** (an audition's switches, its end, `again`'s replaced group put back).
  - `then: Option<Put>`: a keep. After `silent` ran, `mix_snapshot::recall(&put.snapshot, Some(&put.only), mix_now)` and run those changes **as one undo step** named for the keep, so undo goes back to the mix before the audition.
  - A switch's changes and the audition's `before` are device-independent document changes in today's model; if a person's audition should not be heard by everyone in a session, that's a session decision (old Studio had one engine).
- **Reads**: `read.get_project` must give `MixVariants::redacted()` (blind groups: labels only, no names, notes, parents, measurements, loudness, trims or mixes, variants in label order). Nobody reads the mapping while it is hidden.
- **Storage** (`loro-project`): map `mix_variants` → group id → `{name, note, roots, only, variants: list of {id, name, note, measurements, parent, mix (a mix_snapshot::Snapshot as the snapshots are stored), lufs, trim_db, stars, picked, comments}, blind: {order, revealed}, matched, audition: {playing, before, trim_db}, kept, ended}`; `mix_variants_active`. Read back with `MixVariants::from_parts`.
- **`.session`**: a `[mix-variants]` section: `group <id> "<name>" note="…" scope=<ids|all> only=<categories> matched=<bool> ended=<bool> kept=<id|-> active=<bool>` and `blind <group> order=<ids> revealed=<bool>`, then per variant `variant <group> <id> "<name>" parent=<snapshot:N|variant:G/N|-> stars=<n> picked=<bool> lufs=<x|-> trim_db=<x> note="…" measurements="…"` with its mix written as the snapshot section writes a snapshot, and `comment <variant> "…"` lines. The audition in progress is not written (it's put back on open). Import: one `restore_mix_variant_group` per group (`MixVariants::building_actions`).
- **Actions table** (edit permission):
  ```
  MixVariants("mix_variants", mix_variants::MixVariantAction, mix_variants::MixVariantAction) {
      CreateMixVariantGroup "create_mix_variant_group" Changes,
      AddMixVariant "add_mix_variant" Changes,
      SwitchMixVariant "switch_mix_variant" Changes,
      RateMixVariant "rate_mix_variant" Changes,
      SetMixVariantsBlind "set_mix_variants_blind" Changes,
      RevealMixVariants "reveal_mix_variants" Changes,
      SetMixVariantLoudness "set_mix_variant_loudness" Changes,
      UnmatchMixVariants "unmatch_mix_variants" Changes,
      KeepMixVariant "keep_mix_variant" Changes,
      EndMixVariants "end_mix_variants" Destroys,
      SetActiveMixVariantGroup "set_active_mix_variant_group" Changes,
      RestoreMixVariantGroup "restore_mix_variant_group" Changes,
  }
  MixRead("mix_read", mix_variants::MixReadAction, mix_variants::MixReadAction) {
      CompareMixes "compare_mixes" Reads,
  }
  ```
  (`end_mix_variants` is `Destroys` because `drop: true` deletes the group; make it `Changes` if the table prefers the common case.) `Refusal::MixVariants(mix_variants::MixVariantError)`. `MixReadAction::answer(&variants, &snapshots, mix)` gives `Vec<mix_snapshot::Difference>`.
- **Loudness match** (`MIX_VARIANTS_MATCH`): for each variant, render `from..to` offline with the variant recalled (render's measuring: the scope's roots post-fader summed, or the master), integrated LUFS; then `set_mix_variant_loudness {lufs}`. The live mix is not touched.
- **Deps**: `actions`, `project` (and `loro-project`, `session-text`) add `mix-variants`. It depends on track, mixer, routing, fx-chain and mix-snapshot, all already under project.
- **Not representable**: after a keep, old Studio set the snapshots' head to `group:name`; `MixSnapshots.head` is a `SnapshotId`. Either add `MixSnapshots.head_variant` or leave the head.

## comping: holds (`comping::CompHolds`, `CompHoldAction`, `CompHoldError`, `Take`, `Kept`)

- **State**: document state, per group comped as one (old: the kit folder's ext state `fts.comp_kept`, `fts.comp_main`). `project::ProjectState.comp_holds: BTreeMap<TrackId, comping::CompHolds>`, keyed by the group's folder track (or whatever the group of tracks comped as one is keyed by once drum-edit's group is wired). Undone with the rest ("one undo step").
- **Storage**: map `comp_holds` → track id → `{main, kept: list of {start, end, take}}`; read back with `CompHolds::from_parts`.
- **`.session`**: in the track's comping section: `main-take "<pass>"` and `kept <start> <end> "<pass>"` lines; each imports as one `set_main_take` / `keep_comp_stretch`.
- **Actions table** (edit permission; the action needs the group's key: wrap as `{group: TrackId, action: CompHoldAction}` the way per-track comping is wrapped):
  ```
  CompHolds("comp_holds", ..., comping::CompHoldAction) {
      KeepCompStretch "keep_comp_stretch" Changes,
      ReleaseCompStretch "release_comp_stretch" Changes,
      SetMainTake "set_main_take" Changes,
  }
  ```
  `Refusal::CompHolds(comping::CompHoldError)`.

## comping: analysis (`comping::CompAnalysisAction`, answers `CompAnalysisAnswer`)

- **Not state.** Reads, run by the engine: `check()` first, then read the group's takes' hits and audio and answer with `quantize_dsp::comp::rank` (rank_takes), `quantize_dsp::seam::best` with `comping_dsp::{seams, allowed, held, moves}` (survey_seams), `comping_dsp::{phrases, clear_of_hits, stay_or_leave}` over `CompHolds::outside` (propose_best_comp). Needs the group to act on (as comp_holds).
- **Actions table** (no permission: reads):
  ```
  CompAnalysis("comp_analysis", ..., comping::CompAnalysisAction) {
      RankTakes "rank_takes" Reads,
      SurveySeams "survey_seams" Reads,
      ProposeBestComp "propose_best_comp" Reads,
  }
  ```
  `Refusal::CompAnalysis(comping::CompAnalysisError)`.
- **Doing what it proposes** is ordinary comping: per track of the group, `add_comp_area` over the stretch (it takes over what it covers; COMP_CHOOSE, COMP_CYCLE, COMP_BEST, COMP_MAIN), `move_comp_area_edge` (COMP_SEAMS, COMP_SEAM_TRIM) and `set_comp_area_fades` (COMP_SEAM_TRIM). Whole-song runs (COMP_BEST, COMP_MAIN, COMP_SEAMS) set a history mark first (history's).

## comping-dsp (`features/project/comping/comping-dsp`, new library)

No wiring: the engine (or the assembly answering `comp_analysis`) calls it. Deps: `comping`.

## history (`features/project/history/history`)

**What it holds.** The project's history as values (`History`: steps, marks, the named step open). It is **not** project state: not in `ProjectState`, not in the `.session` text (the text is the state; a `.session` alone starts a new history, losing undo, branches and marks, as the owner decided). It lives in the store beside the Loro updates: `session-history`'s `.session-history` (Turso). That store leaves branches, checkpoints and labels out on purpose, so this is the contract it builds to:
- a step = one kept update: keep `NewStep` beside each `Store::append` (columns `by_person`, `by_device`, `action`, `label`, `kind`, `track`, `block`, `fields`, `at`, `named`), and put `label` and `named` in the Loro commit message too, so every device in a room shows a named step as one;
- marks: a table `marks(name primary key, at_update, at)`;
- the named step open: memory only (it is dropped after `timeout_s`; a restart drops it, as old Studio did);
- in memory, `History::forget_before` keeps `KEPT` (2000) steps for readers.

**Undo of a named step.** `project`'s `HistoryAction::Undo` must take back every step whose `named` is the same as one step (`loro-project` groups those commits). Without it, `begin_history_step` only labels.

**Requests.** `actions::Request` gains the guard beside `by`: `if_revision: Option<history::Revision>` and `step: Option<String>` (or one `guard: history::RunGuard`), read from the call like `BY`. The engine, for every `Changes`/`Destroys` request: `history.admit(&guard, now)?` (refusal `HistoryError::Stale`/`Ahead`, old `code: "stale"`), run it, then `history.record(NewStep { by, action: Some(name.to_string()), label, kind, track, block, fields, when: now })`. `revision` goes in every answer.

**Action table** (`features/control/actions/actions/src/lib.rs`; contract key `project_history`, since `history` is taken by `project::HistoryAction`):
```
ProjectHistory("project_history", history::HistoryAction, history::HistoryAction) {
    BeginHistoryStep "begin_history_step" Changes,
    EndHistoryStep "end_history_step" Changes,
    MarkHistory "mark_history" Changes,
    RemoveHistoryMark "remove_history_mark" Changes,
    RestoreHistory "restore_history" Changes,
}
ProjectHistoryRead("project_history_read", history::HistoryQuery, history::HistoryQuery) {
    ListHistory "list_history" Reads,
    ListChanges "list_changes" Reads,
}
```
`needs_const`: `project_history` needs editing; `project_history_read` nothing. `restore_history` is one undoable step: the store applies the old state as one Loro commit, then `History::apply` records it. `Engine::run` places both outside `ProjectAction` (they act on the store, not the state). Deps: `actions` += `history`; `studio-engine` += `history`.

## project-file (`features/project/project-file/project-file`)

**Where.** A feature folder of its own, not `features/project/document/`, which holds the document and its store (another worker's). **What it holds.** `ProjectFile`: the song open (`SongFile`: title, its session folder, the versions, which is open, unsaved), the open in progress (`Opening`), the songs opened lately. **Not document state and not synced**: it's this device's files. Versions are what the file keeps (each a session folder: `SongFile.path` is the song's folder, a checkpoint `<folder>/<name>`, as old `Song.session/Organized`); recent goes in the app's settings (e.g. `$XDG_CONFIG_HOME/studio/recent.json`); `Opening` is memory. No `.session` section.

**The implementation** (to build: `project-file-store`, kind impl, same folder): runs `ProjectFile::apply` first, then the disk: `new_session` → `SessionHistory::create` and the project's own actions (the form's regions via `parse_section`, count-in and song markers, tempo); `open_session` → `SessionHistory::open`, then `ProjectFile::opened` (or `failed`); `save_session` → `SessionHistory::save`; `checkpoint_session` → save, then copy the history as a fork (Loro `fork`, a new `.session-history`); `backup_session` → fold the WAL, copy to `backup_path`, never overwrite (`ProjectFileError::AlreadyThere`), open the copy and fill `IntegrityCheck`; `prune_checkpoints` → `prune_plan`, delete each removed version's folder; `check_saved_session` → open the folder as a second `SessionHistory`, diff the two `ProjectState`s, `SavedCheck`. Every edit calls `ProjectFile::edited`.

**Action table:**
```
ProjectFile("project_file", project_file::ProjectFileAction, project_file::ProjectFileAction) {
    NewSession "new_session" Changes,
    OpenSession "open_session" Changes,
    SaveSession "save_session" Changes,
    CheckpointSession "checkpoint_session" Changes,
    BackupSession "backup_session" Changes,
    PruneCheckpoints "prune_checkpoints" Destroys,
    CheckSavedSession "check_saved_session" Reads,
}
ProjectFileRead("project_file_read", project_file::ProjectFileQuery, project_file::ProjectFileQuery) {
    ListVersions "list_versions" Reads,
    ListRecent "list_recent" Reads,
    GetOpening "get_opening" Reads,
    GetSongFile "get_song_file" Reads,
}
```
`needs_const`: `project_file` loading (it replaces what everyone has open); `project_file_read` nothing. If save should need only editing, split `save_session`/`checkpoint_session`/`backup_session` into a third key. None of these is a `ProjectAction` or an undo step (prune is not undoable: hence `Destroys`). Deps: `actions` += `project-file`; `studio-engine` += `project-file` (and the store, when built).

## jobs (`features/engine/jobs/{jobs,jobs-conformance,jobs-fake}`)

**What it holds.** The engine's background work (`JobBoard`). Not document state, not saved, not synced: the engine's own, for its lifetime.

**Assembly.** One `Jobs` in `studio-engine`, wrapped in `architect::Traced` once. `jobs-fake::BoardJobs` already keeps the rules (a `Mutex<JobBoard>`); the engine can use a `jobs-engine` impl that is the same few lines, or the integrator may decide BoardJobs is the implementation and re-kind it (`impl`). Whatever does long work takes a `jobs::JobsRef`: render and listening (`render`), media loading and peaks (`media-store`), open/save (`project-file-store`); each `start`s, `progress`es per block, looks at `is_cancelled` between blocks and `finish`es on every path.

**Action table:**
```
Jobs("jobs", jobs::JobsAction, jobs::JobsAction) {
    ListJobs "list_jobs" Reads,
    CancelJob "cancel_job" Changes,
}
```
`needs_const("jobs")`: nothing (it stops this engine's own work, touching neither the song nor playback). `Engine::run` calls `jobs::run(&jobs, &action)`. Deps: `actions` += `jobs`; `studio-engine` += `jobs` (and the impl).

**Layout.** New crates need `cargo xtask layout --record` (integrator): history 0, project-file 0, jobs 2, jobs-conformance 1, jobs-fake 0.

## Group: (song-key, song-chart, vocal-leveling, render-ahead, performance-meter, project-export; additions to automation and audio-device)

Every new action enum is new: no variant or field was added to an enum or
struct the `actions` table, `project` or `project-document` already match.
Each is a new `actions!` entry (contract key, enum) in
`features/control/actions/actions/src/lib.rs`. Bare names checked unique
against the catalog and the rest of this branch.

| table entry | enum | lines |
|---|---|---|
| `SongKey("song_key", song_key::SongKeyAction, …)` | `song_key::SongKeyAction` | `SetKeyChange "set_key_change" Changes`, `RemoveKeyChange "remove_key_change" Changes`, `ChangeSongKey "change_song_key" Changes` |
| `SongChart("song_chart", song_chart::SongChartAction, …)` | `song_chart::SongChartAction` | `SetChart "set_chart" Changes`, `ClearChart "clear_chart" Changes` |
| `VocalLeveling("vocal_leveling", vocal_leveling::LevelerAction, …)` | `vocal_leveling::LevelerAction` | `SetLeveledItem "set_leveled_item" Changes`, `RemoveLeveledItem "remove_leveled_item" Destroys`, `SetLevelerStage "set_leveler_stage" Changes`, `SetLevelerExpanded "set_leveler_expanded" Changes`, `RemoveLeveler "remove_leveler" Destroys` |
| `AutomationItems("automation_items", automation::AutomationItemAction, …)` | `automation::AutomationItemAction` | `AddPool "add_pool" Changes`, `SetPoolPoints "set_pool_points" Changes`, `SetPoolLength "set_pool_length" Changes`, `RemovePool "remove_pool" Destroys`, `AddAutomationItem "add_automation_item" Changes`, `MoveAutomationItem "move_automation_item" Changes`, `SetAutomationItemBounds "set_automation_item_bounds" Changes`, `SetAutomationItemLoops "set_automation_item_loops" Changes`, `RemoveAutomationItem "remove_automation_item" Destroys` |
| `LiveTracks("live_tracks", render_ahead::LiveTrackAction, …)` | `render_ahead::LiveTrackAction` | `SetTrackRenderLive "set_track_render_live" Changes` |
| `RenderAhead("render_ahead", render_ahead::RenderAheadAction, …)` | `render_ahead::RenderAheadAction` | `SetRenderAhead "set_render_ahead" Changes` (device setting: no undo step, `needs` none) |
| `AudioOutput("audio_output", audio_device::OutputAction, …)` | `audio_device::OutputAction` | `ChooseOutput "choose_output" Changes` (device setting: no undo step, `needs` none) |
| `read::ReadAction` (new variants) | | `GetChart "get_chart" Reads` → `song_chart::ChartSummary`; `GetChartAt "get_chart_at" Reads` (`at: Option<f64>`) → `song_chart::ChartPlace`; `GetPerformance "get_performance" Reads` (`sort: performance_meter::TrackSort`, `limit`) → `PerformanceMeter`; `GetAudioHealth "get_audio_health" Reads` → `Option<AudioHealth>` |
| request (proposed) | `project_export::ExportRequest` | `export_project` Reads → `project_export::Exported`, after `project_export::file_name`; needs the `.RPP` writer first |

## Document state (all three places: loro-project, session-text, the table)

| state | where in `project` | `.session` section | notes |
|---|---|---|---|
| `song_key::SongKey` | `ProjectState.key` | `key`: `key <at> <root name> <major\|minor>` per change, time order | `change_song_key` runs in one step with `item.set_pitch` per item of `song_key::plan(..).pitched` (pitch + `interval`) and `song_chart.set_chart` (chord-chart `transpose_source`) |
| `song_chart::SongChart` | `ProjectState.chart` | `chart`: the text verbatim (heredoc); absent when none | Loro text so typing merges |
| `vocal_leveling::VocalLevelers` | `ProjectState.levelers` | `levelers`: `leveler <track> expanded=…`, `dial <stage> on=… amount=…`, `leveled <item> origin=…`, `curve <stage> t:db[:hold]…`, `bypass <stage>…` | a removed track/item drops its entries; every action runs with `automation.write_points` on the item's `item_volume` envelope (`Leveler::gain_db_at` at the curves' points) |
| `automation::AutomationItems` | beside `ProjectState.automation` | under `automation`: `pool <id> length=…` + points; `item <id> envelope=… pool=… at=… length=… offset=… loops=…` | `apply(&automation, …)`; `retain_envelopes` when an envelope goes; the player reads `AutomationItems::value_at` |
| `render_ahead::LiveTracks` | `ProjectState.live_tracks` | `live = true` on the track's line | `retain` when a track goes |

## Not document state (say where it lives)

- `render_ahead::RenderAhead`, `audio_device::OutputChoice`: this device's
  engine settings, kept with the engine (old `~/.config/fts/…`), never in
  the document or synced. A change reopens the audio device.
- `performance_meter::{PerformanceMeter, AudioHealth}`: the engine's
  latest readings, read only.
- `vocal_leveling::{LevelRequest, Leveled}`, `song_chart::ChartApplied`,
  `automation::by_section::*`, `project_export::*`: requests, answers and
  pure planners; no state.

## Cargo

`project`: `song-key`, `song-chart`, `vocal-leveling`, `render-ahead`.
`actions`: those, `performance-meter`, `audio-device` (already reachable?
check), `project-export`. Layout: the new crates are unrecorded in
`layout-budget.txt`; `vocal-leveling` (on `item`, `track`) and
`render-ahead` (on `track`) raise those crates' counts by one each.
