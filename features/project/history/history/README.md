# history

The project's history as values: every step (who, which action, what it changed, when), named steps that gather several calls into one undo (an agent's `Agent: tighten snare`), marks to go back to by name, the revision a call was read at, and restoring a step or a mark as one new step. Undo and redo stay `project`'s.

The store isn't here: `session-history` keeps the Loro updates and leaves branches, checkpoints and labels out on purpose. This is the contract its history is built to. Versions of the file (checkpoints, alternatives) are `project-file`'s.

## Wiring

Not project state and not in the `.session` text: it is kept in `.session-history` beside each update (a step's fields), with a `marks` table. `actions::Request` gains `if_revision` and `step` (`RunGuard`); the engine calls `History::admit` before and `History::record` after every change. The action table gets two keys, `project_history` (begin/end_history_step, mark_history, remove_history_mark, restore_history; needs editing) and `project_history_read` (list_history, list_changes). `project`'s undo must take back a named step whole. Full detail: `features/project/WIRING-remaining.md`.
