# automation

Envelopes over any parameter (`Automation`, `AutomationAction`), automation
items and their pools (`AutomationItems`, `AutomationItemAction`, in
`items.rs`), and a move made section by section (`by_section`).

## Wiring (automation items, added on `rw/remaining-contracts`)

- **State**: `AutomationItems` (pools and items) in the project document
  beside `Automation`; removing an envelope removes its items
  (`AutomationItems::retain_envelopes`). What an envelope plays is
  `AutomationItems::value_at`, so the engine's player reads both.
- **`.session`**: under `automation`, a `pool <id> length=<s>` line with its
  points, and per item `item <id> envelope=<id> pool=<id> at=<s>
  length=<s> offset=<s> loops=<bool>`.
- **Actions** (contract `automation_items`): `AddPool "add_pool" Changes`,
  `SetPoolPoints "set_pool_points" Changes`, `SetPoolLength
  "set_pool_length" Changes`, `RemovePool "remove_pool" Destroys`,
  `AddAutomationItem "add_automation_item" Changes`, `MoveAutomationItem
  "move_automation_item" Changes`, `SetAutomationItemBounds
  "set_automation_item_bounds" Changes`, `SetAutomationItemLoops
  "set_automation_item_loops" Changes`, `RemoveAutomationItem
  "remove_automation_item" Destroys`. `apply` takes the `Automation` it
  checks envelopes and ranges against.
- **By section**: no state; `by_section::plan` then `ramps` (one
  `automation.write_points`) or `pooled` (pools and items as the actions
  above), one step. The section levels (`SectionFacts`) are measured by an
  implementation from the recordings' peaks.

## Where automation is heard (#1125)

The engine's timeline is an event medium delayed like audio: every fader
and slot evaluates its envelopes at the place of the audio arriving at it.
So automation follows latency compensation with no offset of its own.

| Rule | Status | Test |
|---|---|---|
| 1. A point at T acts on the audio drawn at T, through any latency up or downstream (it comes out as late as that audio does) | holds | `studio-engine` `plugins::a_ramp_after_a_latent_plug_in_is_heard_on_its_frames` (64 frames late); `automation::every_shape_over_a_sine_nulls_against_the_curve_at_every_block_size` |
| 1b. A latent plug-in's own parameter gets the value for the audio it consumes (its input time); its inner delay is its own | holds | `plugins::automating_a_hosted_plug_ins_gain_is_heard_within_a_hundredth_of_a_db` |
| 2. A live (unpadded) path evaluates at the playhead | by construction (no lookahead exists) | not yet |
| 3. Tracking constraint changes latencies, not lanes | by construction | not yet (needs #991's toggle in the engine) |
| 4. Render-ahead: an ahead chain reads lanes at its own early place; an envelope edit is an edition from its first changed time; a touch is a hold edition | not built | waits on #941 wiring render-ahead into the engine |
| 5. Written points are stamped where they were heard | partly: the writer takes the time it's given (the playhead, or `at`) | audio-side capture not yet |
| 6. Offline equals live equals ahead | not tested | the engine has no stepped-clock real-time driver; the null device runs on the wall clock |
| 7. Values shown at heard time | not built | the lane (#1105) and rings (#878) |
| 8. A loop wrap jumps on its frame; a locate plays the new place's value at once | holds | `automation::a_loop_wrap_jumps_on_the_frame` (blocks of 64 and 333) |

## Two people on one envelope (#1126)

How the shared document (`loro-project`) merges an envelope two people
edit at once. Each point is a record of its own (`<envelope>/<point>`),
one field per fact:

| Rule | Holds | Test (`loro-project`, two copies of a document) |
|---|---|---|
| Concurrent adds both stay | when the two use different point ids: a client places points under its own range (`PointId::of_person`, `place_point`); `add_point`'s next free id is for one person (two people's `add_point` at once can pick the same id, and one is lost) | `two_people::concurrent_point_adds_both_stay` |
| A delete beats a concurrent move | yes | `two_people::a_delete_beats_a_move` |
| Two moves of one point keep each one's latest field | yes (time from one, value from the other) | `two_people::two_moves_of_one_point_keep_each_ones_change` |
| Two write passes over overlapping spans never interleave | **not yet**: a pass is stored as its points, so two passes at once keep both people's points in the overlap. Needs a pass stored as "this span replaced", with the later pass owning the overlap | — |
| A touch is held: a second person's begin on it is refused | yes, as `Held` (one writer); who holds it (`Held { by }`) waits on presence (#930) | `automation-writing-conformance::one_hand_at_a_time` |
| One undo step per pass, drag, typed value or bulk edit | yes: each is one action | `automation-conformance`, `automation-writer` |
| A snapshot recall onto an automated parameter is refused per parameter (`Automated`), or written in with `write: true` | not here: the mix snapshots' (#908) | — |
