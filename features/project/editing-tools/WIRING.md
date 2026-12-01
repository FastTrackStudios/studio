# Wiring the editing tools into the project (done; the engine on `rw/editing-engine`)

Wired on `rw/wire-remaining`: the state is in `project`, stored by
`loro-project`, written and imported by `session-text` (the `editing`,
`edit-events` and `edit-zones` sections), and named in the `actions` table
(`editing.*`, `edit.*`, `edit_read.*`). To keep every bare name unique the
Rust names changed: `AddEditGroup`, `RemoveEditGroup`, `RenameEditGroup`,
`RemoveEditEvents`, `AddSnappedEvent`, `QuantizeEvents`; `EditRequest` and
`EditQuery` are tagged `action`, as the dispatch is. The engine answers
`edit.*` and `edit_read.*` as not served until an editing engine is built.
What was asked for, kept as the record:

## `project` (the contract)

- **State**: `ProjectState` gets `editing: editing::Editing` (serde default:
  empty). It is document state, changed only by actions.
- **Action**: a variant `ProjectAction::Editing(editing::EditingAction)`. Apply
  it by delegating to `Editing::apply`, mapping errors to
  `ProjectError::Editing(editing::EditingError)`.
- **Cross-contract rules** (the project's own, like the comping lane rule):
  - `SetGroupTracks` / `AddGroup`: every `GroupTrack::track` must exist (the
    `track` contract).
  - `SetTrackLanes`: both `EditLanes` lanes must be lanes of that track's
    comping.
  - `RemoveTrack` drops the track from any edit group.
  - Removing a lane clears `lanes` of a group track that names it.
- **Computed edits**: `EditRequest` is not a `ProjectAction`. The `Editor`
  service (`editing::service`; `editing-engine` implements it, built on
  `rw/editing-engine`) runs it:
  1. `check` it.
  2. Read the audio and run the libraries (`placement-dsp`, `slip-dsp`,
     `slicing-dsp::render`, `quantize-dsp`, `edit-plan-dsp`, `event-dsp`).
  3. Apply the resulting `EditOutcome` as one batch, which is one undo step:
     `comping` as the track's comping action, then `items` as
     `ProjectAction::Item`, then `editing` actions as `ProjectAction::Editing`
     (changed from editing-first on `rw/editing-engine`: the project refuses
     an item on a lane, and a group's lanes, before the lane exists).
     `notes` go to the MIDI item contract (`midi-item`, not built).
     `levels` wait for `item` to have a take volume envelope. `mark` is a
     history mark set before the batch.
- **Reads**: `EditQuery` is answered by the same engine service from the
  document and the audio.

## `project-document` / `loro-project` (storage)

- Store `Editing` as a map keyed by `EditGroupId`, one entry per group.
- Within a group, keep `events` as a map by `EventId` and `zones` by `ZoneId`,
  so two people marking two events both keep their change.
- `settings`, `detect`, `preset`, `note_map` and `plan` are one value each.
- Events can run to thousands per song, so they should be their own Loro
  container, not one list value.

## `session-text` (the `.session` file)

A section `editing`, one block per group:

```
editing {
  group 1 {
    name "Drums"
    preset drums            # or the preset inline
    linked 3                # group slot, if any
    track 10 { classes [Kick] key false reference true weight 1 lanes { source 1 edit 2 } }
    settings { grid 8 target Guided strength 1 ... }   # only what differs from the preset's
    detect { trust Auto crest_db 5 retrig_ms 40 key_under_db 24 }
    note_map { Kick 24 }
    plan [ { where { sections ["Verse 1"] } grid 12 } ]
    zones [ { id 1 start 12.5 end 14.0 kind Fill origin Approved grid 24 note "" } ]
    events [ ... ]          # id class at take peak_db confidence heard flags origin ride placed velocity
  }
}
```

Events may be written in a compact row form (a header and one row per event),
as the old `HITS_LIST compact` did.

## The `actions` table (`features/control/actions/actions/src/lib.rs`)

```
Editing("editing", editing::EditingAction) {
    AddEditGroup "add_edit_group" Changes,
    RemoveEditGroup "remove_edit_group" Destroys,
    RenameEditGroup "rename_edit_group" Changes,
    SetGroupTracks "set_group_tracks" Changes,
    SetTrackLanes "set_track_lanes" Changes,
    LinkGroup "link_group" Changes,
    SetPreset "set_preset" Changes,
    SetSettings "set_settings" Changes,
    SetDetectSettings "set_detect_settings" Changes,
    SetNoteMap "set_note_map" Changes,
    SetPlan "set_plan" Changes,
    AddEvent "add_event" Changes,
    RemoveEditEvents "remove_edit_events" Destroys,
    MoveEvent "move_event" Changes,
    MarkEvents "mark_events" Changes,
    RenameEvents "rename_events" Changes,
    ReplaceFound "replace_found" Changes,
    SetPlaced "set_placed" Changes,
    AddZone "add_zone" Changes,
    EditZone "edit_zone" Changes,
    RemoveZone "remove_zone" Destroys,
    ReplaceFoundZones "replace_found_zones" Changes,
}
EditRequest("edit", editing::EditRequest) {
    SetUpLanes "set_up_lanes" Changes,
    Detect "detect" Changes,
    AddSnappedEvent "add_snapped_event" Changes,
    Apply "apply" Changes,
    Fix "fix" Changes,
    Plan "plan" Changes,          // Reads unless `apply`
    QuantizeEvents "quantize_events" Changes,
    Requantize "requantize" Changes,
    Revert "revert" Changes,
    Place "place" Changes,
    Stretch "stretch" Changes,
    Delete "delete" Destroys,
    RemoveSpan "remove_span" Destroys,
    Level "level" Changes,
    FindZones "find_zones" Changes,
    GridFromNotes "grid_from_notes" Changes,
    EventsToNotes "events_to_notes" Changes,
    KeyFromEvents "key_from_events" Changes,
    RenewIds "renew_ids" Changes,
    Bench "bench" Changes,
}
EditQuery("edit_read", editing::EditQuery) {
    Events "events" Reads,
    Explain "explain" Reads,
    Audit "audit" Reads,
    Bars "bars" Reads,
    Slices "slices" Reads,
    Review "review" Reads,
    Compare "compare" Reads,
    Groove "groove" Reads,
    NotesInStep "notes_in_step" Reads,
    NoteMap "note_map" Reads,
    Fundamental "fundamental" Reads,
    Settings "settings" Reads,
    DetectSettings "detect_settings" Reads,
    Zones "zones" Reads,
    ChangeList "change_list" Reads,
    Scope "scope" Reads,
}
```

The coverage table's rows `drum-edit` and `editing-tools` (49 ids) map one by
one as in `ACTIONS.md`.
