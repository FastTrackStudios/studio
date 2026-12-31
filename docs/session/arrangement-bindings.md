# Arrangement gesture compatibility

The active mouse map is in `timeline-view-model/src/bindings.rs`. Its drag rows
feed `tools::profile`. The tools resolve a press by target, button, click
count and exact modifiers. For example a double-click on a gain line resets
gain before the enclosing clip can open. The item page defines the reach of
`@start` and `@end` on both sides of the edge. Extra hit areas stay available
to extensions. The first unknown area in a page is logged by page and name.

## Earlier actions

These are the 41 rows from `daw-view-kit/src/mousemap.rs` at `6985ad98f`,
grouped by action. In the table, “Ctrl combinations” covers Ctrl alone and
with Shift, Alt or both. An unresolved combination has no guaranteed equivalent.
The comparison does not change anyone's shortcuts.

| Old action and location | Rows | Current gesture or gap |
|---|---:|---|
| SetEditCursor on empty space and ruler | 2 | Click ruler. Empty space clears selection unless mapped to `click.cursor`. |
| MarqueeSelect and MarqueeAdd | 3 | Drag a lane, Shift to add. Shift+Alt is unresolved. |
| TimeSelection | 1 | Drag ruler or Alt-drag an empty lane. |
| MoveRazorArea and ResizeRazorArea | 2 | Drag an area. A separate edge resize binding is unresolved. |
| RemoveRazorArea on body or edge | 2 | A plain click clears razor selection, without a dedicated edge target. |
| FadeIn or FadeOut by side | 1 | Drag either fade handle. |
| SelectItem and MoveItem | 2 | Click or drag the item. |
| TrimLeft and TrimRight | 2 | Drag start or end. |
| RazorArea on lane and both edges, Ctrl combinations | 12 | Ctrl draws, Ctrl+Shift adds. Ctrl+Alt with or without Shift is unresolved on these targets. |
| FadeShape, Ctrl combinations | 4 | Shift cycles shape and Alt bends the curve. The earlier four chords are unresolved. |
| ToggleItemSelection, Ctrl combinations | 4 | Ctrl-click changes membership. Extra modifiers are unresolved. |
| RazorArea on item body | 2 | Ctrl draws and Ctrl+Shift adds. |
| SlipItem | 2 | Ctrl+Alt drags the source. Adding Shift is unresolved. |
| CopyItem | 2 | Alt-drag. Adding Shift at press is unresolved. |
| Nothing | 0 | A miss, with no binding. |

## Shortcut comparison

The five profile directories under `reaper-input/config/config` at the same
revision were read with the current section loader and key parser. Later
bindings replace earlier duplicates in the same context. The comparison
looked up each surviving sequence in its context, with global fallback.
“Same” means the same call or a matching numeric ID translation in
`factory-settings/src/reaper.rs`. Different names can still be aliases.
“Other call” flags a potential conflict. A prefix or miss has no direct call.

| Profile directory | Parsed | Replaced | Numeric IDs mapped | Same | Other call | Prefix or miss |
|---|---:|---:|---:|---:|---:|---:|
| ableton | 2 | 0 | 2 | 2 | 0 | 0 |
| fasttrackstudio | 404 | 2 | 63 | 38 | 82 | 282 |
| logic | 123 | 1 | 60 | 9 | 45 | 68 |
| pro-tools | 5 | 0 | 2 | 1 | 1 | 3 |
| reaper | 161 | 7 | 83 | 18 | 54 | 82 |

For example, ID 40044 on Space resolves to `command.play_stop`. ID 40042
maps to `command.project_start`, while Enter resolves to
`command.go_to_start`. These count as different calls.

Keep custom key and mouse import explicit. Use the preview in
[Editing](editing.md#reaper-keys) to see unmatched IDs and collisions.
Personal assignments win. Scripts and macros are never imported as actions.
Use [the mouse map](tools.md#binding-it) to assign a local tool.

## Earlier kit tests

The 28 tests in `kit/daw-view-kit` at that revision cover the following
groups. The table records scope, including checks without a gesture equivalent.

| Tests | Earlier coverage | Current comparison |
|---:|---|---|
| 2 | Squeezing source and detecting unused allowances | Old source gate only. No input equivalent. |
| 5 | Frame samples, lateness, slowest percentile, traces and empty gaps | Performance instrumentation. No gesture equivalent. |
| 3 | Label round trip, sorting effects by cost and summarising series | Metering and sorting. No gesture equivalent. |
| 6 | Replan after moving a hit, slicing, editing a track, unchanged input, changing a track and switching lanes | Check published item positions and preview versus release. Exact old planner equivalence remains unverified. |
| 8 | Reload, palette fields, token names, editor declarations and painting, valid colours, defaults and fallback | Theme loading and fallback. Test default and custom target geometry. Palette parity is outside the gesture tests. |
| 2 | Slim ruler menu and tempo lane outside track rows | Tempo remains a song band. The old slim menu has no direct equivalent. |
| 2 | Every request handled once and no control bypassing the action list | Factory profile tests cover routing. No whole-application source gate is claimed. |
