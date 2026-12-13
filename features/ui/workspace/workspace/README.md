# workspace

The window's workspace as values and rules: its mode and each mode's phase, whether panels are
being arranged, the four edge docks, the screensets and which is shown (`Workspace`,
`WorkspaceAction`), the changes a dock control asks for in the tree of panels (`DockAction`,
mirrored from `dock-model`'s `DockIntent`), and which window the engine's window actions drive
(`WindowTarget`, `WindowsAction`).

None of this is the project's. It is never in the project document, never synced as document
state and never undone:

| State | Kind (guide `state/kinds.md`) | Where it lives |
|---|---|---|
| `mode`, phases, `arranging` | View | the window's own signals; a screenset recalled sets them again |
| edge docks, docks hidden, screensets, `form` | Device | this machine's settings file, beside the screensets' layouts |
| the dock tree (`DockAction`s carried out) | Device | `dock_model::Dockspace`, in the screensets' working copy |
| `WindowTarget` | View (the engine's, of its windows) | the engine's memory, never saved |

`dock-model` is a library and a contract may depend only on contracts, so the dock's vocabulary is
mirrored here (string ids where the dock has UUIDs, as the old `SESSION_PANEL_*` arguments carried
them), not depended on.

## Wiring

- Actions table (`features/control/actions/actions/src/lib.rs`): three new contracts, none needing a
  permission (they belong to one person or machine; add none of them to `needs_const`'s `edits`):

  ```
  Workspace("workspace", workspace::WorkspaceAction, workspace::WorkspaceAction) {
      SetMode "set_mode" Changes,
      SetPhase "set_phase" Changes,
      SetArranging "set_arranging" Changes,
      SetDocksHidden "set_docks_hidden" Changes,
      SetEdgeSize "set_edge_size" Changes,
      SetEdgeShown "set_edge_shown" Changes,
      SetFormClass "set_form_class" Changes,
      SetTheme "set_theme" Changes,
      RecallScreenset "recall_screenset" Changes,
      SaveScreenset "save_screenset" Changes,
      SaveScreensetAs "save_screenset_as" Changes,
  }
  Dock("dock", workspace::DockAction, workspace::DockAction) {
      MovePanel "move_panel" Changes,
      AttachPanel "attach_panel" Changes,
      OpenPanel "open_panel" Changes,
      DuplicatePanel "duplicate_panel" Changes,
      ClosePanel "close_panel" Changes,
      ShowPanel "show_panel" Changes,
      MaximizePanel "maximize_panel" Changes,
      TogglePanelKind "toggle_panel_kind" Changes,
      SetStackChrome "set_stack_chrome" Changes,
      SetSplitShare "set_split_share" Changes,
      SetFloatBounds "set_float_bounds" Changes,
  }
  Windows("windows", workspace::WindowsAction, workspace::WindowsAction) {
      NoteWindow "note_window" Changes,
      TargetWindow "target_window" Changes,
  }
  ```
- `apps/studio/engine-assembly`: like `Action::Timeline`, these are held by a window or a device, not the
  engine: answer `NotServed` until the screens' assembly serves them (`Windows` is the one the
  engine itself would hold, once it has several windows).
- Not `project`, `loro-project` or `session-text`: no `.session` section.
- `dock-model` (proposed, its owner's change): `impl From<workspace::DockAction> for DockIntent`
  (ids parsed from their strings), and its host checks `DockAction::check` before applying, answering
  its `DockError`s as this crate's `NoPanel`/`NoStack`/`NoSplit`/`NoFloat`.
- Record its budget line: `cargo xtask layout --record` (it recompiles 0).
