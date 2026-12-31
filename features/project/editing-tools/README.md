# One undo a gesture

What one Undo takes back, when several edits are one step, and what an edit
does when somebody else has changed the song since. What happens when two
people change one thing at the same moment is in
[`CONFLICTS.md`](../../session/sync/CONFLICTS.md).

## The rules

- **One gesture, one step.** From a press to its release, however many
  values it went through. A step is named by its first edit
  (`ProjectAction::undo` in [`undo.rs`](../document/project/src/undo.rs)
  names every action's).
- **Undo is each person's own**, and an agent's edits are its own. It takes
  back what you did and leaves everything else.
- **What others have changed since stays.** Undo takes back the rest of the
  step and the window says what it kept, and whose. When all of it was
  changed, Undo says so and the next Undo is the step before.
- **Undo never takes out what others work in.** A track, an item or an effect
  of yours that carries somebody else's item, child track, automation or
  effect stays, and Undo says who.
- **An edit worked out earlier is refused only if its own part changed.** A
  batch, a preview or a long quantise carries the revision it was made at
  (`if_revision`). An edit elsewhere in the song since then doesn't stop it.
  The refusal (`stale`) lists what did.
- **What isn't in the song isn't in Undo**: the cursor, the time selection,
  the item selection, a razor area, zoom, snap, a drag not let go of yet.

## The gestures

| Gesture | The step | One step from … to | If somebody else changed it since |
|---|---|---|---|
| Drag an item (move) | Move item | press to release, all of the selection | your release is placed over theirs, and they are told |
| Drag an item with Copy held | Copy item | press to release | nothing to meet: it's a new item |
| Drag an edge | Trim item | press to release | their move to another track stays |
| Drag a fade, a fade's curve | Item fades, Fade shape | press to release | the later stands, each fade its own |
| Slip | Slip item | press to release | the later stands |
| Nudge (a held or repeated key) | the first nudge's | the first press until another key, another edit, or 1.5 s with none | as a move |
| Split at the cursor | Split item | the key, all items it cuts | both cuts are made |
| Delete | Remove item, Remove track | the key, all of the selection | what they were working on comes back |
| Fader, pan, width, send level | Track volume, Track pan, … | press to release, a group's members too | the later stands |
| Typed value, double-click to reset | the control's | the one edit | the later stands |
| Swipe a comp | Comp | press to release, all grouped mics | see the comp rows in `CONFLICTS.md` |
| Quick swap, promote a phrase | Comp from lane | the key, all grouped mics | as a swipe |
| Rate a take | Rate take | the key | the later stands |
| Quantise, tighten, align, tune | the command's name | the whole command | refused if its items changed; else one whole edit stands |
| Draw notes, drag notes | Edit item | press to release | each note its own |
| Draw automation | Automation | press to release | each point its own |
| Automation pass (touch, latch, write) | the pass | the first value written until the write ends | Undo keeps the points somebody has moved since, and takes back the rest |
| A recording | Record | record to stop, all armed tracks | the takes stay, however the track was changed |
| An agent's batch | its `label` | the batch | refused if what it touches changed since its `if_revision` |
| Between Begin and End history step | the name given | begin to end; the window's own edits join | each edit its own |

Undo in the middle of a drag takes back what the drag has done so far. What
the hand does after that is another step.

Undo in the middle of an automation ride drops the ride: nothing of it is
written, the control goes back to its envelope, and the next Undo is the
history's. A hand still on the control is heard till it lets go, and writes
nothing more.

## Where it's tested

- `apps/studio/src/tests/keys.rs`: `held_nudges_coalesce`,
  `a_nudge_ends_at_another_key_or_when_its_key_is_heard_no_more`.
- `apps/studio/src/tests/together.rs`: `each_undoes_their_own_steps_only`,
  `a_fingers_drag_is_heard_as_it_goes_and_is_one_undo`,
  `an_undo_in_the_middle_of_a_drag_takes_back_what_it_has_done_so_far`,
  `an_undo_says_what_it_left_and_whose_it_is`.
- `apps/studio/engine-assembly/src/tests/engine.rs`:
  `a_stale_outcome_is_refused_only_when_its_scope_changed`.
- `apps/studio/engine-assembly/src/tests/taken_back.rs`: Undo during a ride.
- `features/project/document/loro-project/src/tests/undo_together.rs`: two
  people's edits, undos and redos at random, in and out of touch, against
  what each step still in force says the song should be (`SEED=` runs one
  again).
  Also `undoing_a_pass_keeps_the_points_somebody_moved_since` and
  `automation_edits_are_named_steps`.
