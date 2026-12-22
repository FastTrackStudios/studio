# Editing tools: old actions → new

Old Studio (`6985ad98f`, `reference/6985ad98f/actions.json`) had 45 actions the
coverage table assigns to `drum-edit` and four to `editing-tools`. None of them
survives as a drum-specific action. Each one becomes a general action of the
`editing` contract. The drum behaviour comes back when that action is used on an
edit group whose preset is `edit_classes_dsp::presets::drums()`, with the
arguments given below.

There are three enums:

- `EditingAction` changes the document. Its pure `Editing::apply` decides each
  change and each refusal.
- `EditRequest` is a computed edit. `check` holds the document's refusals.
  Running it gives an `EditOutcome`: ordinary editing, item and comping actions,
  plus MIDI notes.
- `EditQuery` is a read.

Every old drum call ran on "the kit". Every new call names its `group` (an
`EditGroupId`), and the kit is the edit group whose preset is `drums`. A `mark`
argument becomes `EditOutcome::mark`, a restore point the host sets first. A
`dry_run` argument means the host computes the outcome and does not apply it.

| Old id | New | Arguments / preset data that reproduce the old behaviour |
|---|---|---|
| `DRUMS_APPLY` | `EditRequest::Apply` | `decisions {targets, remove, delete, rides}` or `list` (a `ChangeList`; `studio.drum-edit/1` still reads). Solved by `slip-dsp`, cut by `slicing-dsp::render` |
| `DRUMS_BARS` | `EditQuery::Bars` | `from_bar`, `to_bar` (64 at most) |
| `DRUMS_BENCH` | `EditRequest::Bench` | `from: nothing / events / targets` (old `hits` → `events`), `list`, `repeat`, `keep` |
| `DRUMS_COMPARE` | `EditQuery::Compare` | `class: "Kick"` (old `piece`), `span`, `window_ms` (60), `limit` (50) |
| `DRUMS_EDIT_EXPORT` | `EditQuery::ChangeList` | the host writes the file (`<song>.drum-edit.<date>.json`); new lists use `studio.edit-list/1` |
| `DRUMS_EDIT_LANES` | `EditRequest::SetUpLanes` | `reset`. The lanes are recorded with `EditingAction::SetTrackLanes`, and the lane copies are `CompingAction`/`ItemAction`s. The names `COMP`/`EDIT` are the host's choice |
| `DRUMS_EDIT_SET` | `EditingAction::SetSettings` | `patch` (the same fields; `lead` is a class label), `reset` (back to the preset's) |
| `DRUMS_EDIT_SETTINGS` | `EditQuery::Settings` | — |
| `DRUMS_FIX` | `EditRequest::Fix` | `fixes: [Move {at, to: Address/Seconds/Ms, class}, Remove {at}, Delete {at}]` |
| `DRUMS_FUNDAMENTAL` | `EditQuery::Fundamental` | `class`, `key` (the trigger track), `sources` (the close mics). The band comes from the drums preset: Kick 35–110 Hz, Snare 120–330 Hz, Tom n 55–300 Hz; or pass `band_hz` |
| `DRUMS_GROOVE` | `EditQuery::Groove` | `where` (sections or spans), `triplets` |
| `DRUMS_HITS_CHECK` | `EditQuery::NotesInStep` | `track` (the view to check: old Studio found `Drum Hits` by name), `span` |
| `DRUMS_HITS_MIDI` | `EditRequest::EventsToNotes` | `track` (the old `Drum Hits` track). Notes come from the drums preset: kick 36, snare 38, toms 45/47/41/43. Each old per-piece `Sample` track is one more call with `classes: [that class]` |
| `DRUMS_LEVEL` | `EditRequest::Level` | `classes` (old `pieces`), `consistency` (none: the preset's kick 75, snare 60, toms 50), `range_db` (6), `whole_song`. Its result is `LevelChange`s; see "not expressible" |
| `DRUMS_PLAN` | `EditRequest::Plan` | `where`, `settings` (`grid_hint`, `anchors` with `class: "Snare"`, `lock_runs`, `prefer`, `plan_fills`), `apply`. Planned by `edit-plan-dsp` with its drums plan preset; the plan is the outcome's `report.plan` (old `targets`/`detail` columns are its fields) |
| `DRUMS_REFERENCE` | `EditQuery::WrittenNotes` | `written: {class}` (old `piece`) or `{note}` (old `pitch`), `span`, `page` (256 a page; old `offset`/`limit`). The drum MIDI is the track named for the group's material and MIDI (`Drum MIDI`); old `track` isn't taken |
| `DRUMS_REFERENCE_MAP` | `EditQuery::NoteMap` (read); `EditingAction::SetNoteMap` (`set`, `clear`) | `set: {"Kick": 24}`, 0 takes one out |
| `DRUMS_REMOVE` | `EditRequest::RemoveSpan` | `span` (old `from`/`to`), `tracks` (old Trig paths → track ids; empty = the whole group) |
| `DRUMS_REQUANTIZE` | `EditRequest::Requantize` | `plan` (kept with `EditingAction::SetPlan`; none uses the last), `keep_manual` |
| `DRUMS_REVERT` | `EditRequest::Revert` | `where` (spans or sections), `hold`, `keep_manual` |
| `DRUMS_REVIEW` | `EditQuery::Review` | `where`, `fills`, `limit` (40) |
| `DRUMS_TRIGGERS_FROM_MICS` | `EditRequest::KeyFromEvents` | `classes` (old `pieces`). The output is MIDI notes on each class's note (the owner's decision: triggers are MIDI), not a WAV of clicks |
| `HITS_ADD` | `EditRequest::AddSnappedEvent` → `EditingAction::AddEvent` | `class` (old `piece`), `at` (old `time`), `now`, `snap`, `note` |
| `HITS_AUDIT` | `EditQuery::Audit` | `span` |
| `HITS_DELETE` | `EditRequest::Delete` | `ids` |
| `HITS_DETECT` | `EditRequest::Detect` → `EditingAction::ReplaceFound` | `span`, `classes` (old `pieces`), `all_takes`, `settings` (old `trust`, `threshold_db`, `crest_db`, `retrig_ms`, `trigger_under_db` → `key_under_db`) |
| `HITS_EXPLAIN` | `EditQuery::Explain` | `id`, or `at` + `class`; `window_ms` (40), `points` (120) |
| `HITS_LIST` | `EditQuery::Events` | `filter {classes, span, playing, bars, take, flag, origin, heard, offset, limit, compact}` |
| `HITS_MARK` | `EditingAction::MarkEvents` | `mark {approve, ghost, bleed, note, ride: {leader, kind: Grace (old grace_of) / Pair (old flam_with)}, no_ride (old no_flam)}` |
| `HITS_MOVE` | `EditingAction::MoveEvent` | `to: To {seconds}` (old `time`) or `By {ms}` (old `by_ms`) |
| `HITS_PLACE` | `EditRequest::Place` (+ `EditingAction::SetPlaced` in its outcome) | `ids` (old `id`/`ids`), `to`, `snap` |
| `HITS_REMOVE` | `EditingAction::RemoveEditEvents` | `ids` |
| `HITS_RENEW_IDS` | `EditRequest::RenewIds` → `EditingAction::RenameEvents` | — |
| `HITS_SETTINGS` | `EditingAction::SetDetectSettings` (with values); `EditQuery::DetectSettings` (none given) | old `trust` `Trigger`/`Mic` read as `Key`/`Signal` |
| `HITS_STRETCH` | `EditRequest::Stretch` | `id`, `to`. Later: the slice before drawn out over the gap, its attack as it was (`Fill::stretch_only`); earlier: the slice before ends sooner. Refuses a slice drawn slower than 0.1× (`RequestError::RateOutOfRange`) |
| `QUANTIZE` | `EditRequest::QuantizeEvents` | `where` (sections or spans), `settings` (every old setting), `lock: "Kick"`, `plan` |
| `SLICES_LIST` | `EditQuery::Slices` | `span`, `track`, `flagged` |
| `TRACK_GRID_FROM_MIDI` | `EditRequest::GridFromNotes` → `EditingAction::ReplaceFoundZones {kind: Grid}` | `span`; approve or reject with `EditZone` |
| `ZONES_ADD` | `EditingAction::AddZone` | `kind: Fill` or `Protect` (old `Exception`) |
| `ZONES_EDIT` | `EditingAction::EditZone` / `RemoveZone` | `change {origin, kind, start, end, note, grid}`; old `remove: true` → `RemoveZone` |
| `ZONES_FIND` | `EditRequest::FindZones` → `EditingAction::ReplaceFoundZones {kind: Fill}` | `span` |
| `ZONES_LIST` | `EditQuery::Zones` | protect zones first, as before |
| `drums_fundamental` (MCP) | `EditQuery::Fundamental` | as `DRUMS_FUNDAMENTAL` |
| `drums_level` (MCP) | `EditRequest::Level` | as `DRUMS_LEVEL` |
| `hits_list` (MCP) | `EditQuery::Events` | as `HITS_LIST` |
| `hits_mark` (MCP) | `EditingAction::MarkEvents` | as `HITS_MARK` |
| `EDIT_SCOPE` | `EditQuery::Scope` (`scope::group_of`) | the tracks pick the edit group, not a `Drums` folder profile |
| `EDIT_QUANTIZE` | `EditRequest::QuantizeEvents` | the group comes from `scope::group_of`; otherwise as `QUANTIZE` |
| `EDIT_REVERT` | `EditRequest::Revert` | as `DRUMS_REVERT`; a stretch is required (`RequestError::NeedsAStretch`) |
| `EDIT_LEVEL` | `EditRequest::Level` | as `DRUMS_LEVEL`, over the selection's `where` |

Old actions that existed only as drum shortcuts and are now a general action
plus a preset:

- `DRUMS_FUNDAMENTAL`'s `range: Kick/Snare/Tom` is the preset's `band_hz`.
- `DRUMS_HITS_MIDI`'s fixed notes are the preset's `note`.
- `DRUMS_LEVEL`'s per-drum consistency is the preset's `consistency`.
- `DRUMS_TRIGGERS_FROM_MICS` works on any class whose group has a key track.
- `EDIT_*`'s "profile" (only `drums`) is the edit group.
