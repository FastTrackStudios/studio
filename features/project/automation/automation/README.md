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

## Only here: a value of its own over a section (`over.rs`)

A fader or a control that is somewhere else in one section and as it is in
the rest of the song. It is an ordinary ride, so every player, lane and
older build knows it; nothing new is in the file.

- **Set**: `SetOver { rides }`, each `Over` one parameter: `rest` (what it
  plays outside the parts), `step` (a switch or a choice) and `parts` (from,
  to, value; no value takes the part away). It sets, never adds: the same
  edit twice is the same ride. Several parameters go in one edit, one undo.
- **Read**: `Envelope::parts()` gives the parts back, or `None` for a ride a
  person has touched. The writer decides, not the shape: every point has to
  be by `Author::Sections`. Setting a part of a ride made by hand is refused
  (`RiddenByHand`).
- **Edges**: the value is reached `LEAD` (25 ms) before the first beat, over
  60 ms on a strip and 150 ms on an effect. A switch changes at once as the
  others' ramps begin. Two parts that touch go straight from one to the
  other.
- **A strip's level** is ridden on `trim_volume`, on top of its fader in any
  automation mode: `ProjectState::set_fader_over` and `fader_over`. A strip
  with a locked volume refuses it.
- **Sections that move**: time cut out or put in moves the ride with the
  song (`CutSpan`, `ShiftSpan`). A section's edge dragged on its own moves
  the ride's edge when whoever drags asks for it,
  `ProjectState::rides_carried`, and sends its answer in the same edit (the
  ruler and the chart do). `set_region_bounds` sent by itself moves the
  region only.

## Where automation is heard (#1125)

Each fader and insert reads the timeline that arrives with its audio.
A downstream fader sees the position delayed by upstream processors.
A hosted insert receives values at its input position and decides how
to apply them internally. The test insert applies its gain after its
own 64-frame delay.

| Path | Timing | Evidence in `studio-engine` |
| --- | --- | --- |
| Fader after a delayed insert | The gain for frame T scales its audio at output frame T + 64. | `plugins::a_ramp_after_a_latent_plug_in_is_heard_on_its_frames` |
| Insert's own gain | Each hosted step starts with the value for that step's first input frame. | `plugins::automating_a_hosted_plug_ins_gain_is_heard_in_reapers_steps_from_the_first_frame` |
| Loop | The wrap frame takes the value at the loop start. | `automation::a_loop_wrap_jumps_on_the_frame` |
| Direct monitoring | Direct inputs can bypass unrelated lookahead. Automatic bypass of latent inserts on the monitored track remains a separate tracking question (#991). | `old_ahead::four_direct_inputs_arrive_once_before_the_unrelated_lookahead` |
| Meter | A track rendered ahead reports levels as its audio reaches the output. | `old_ahead::a_meter_ahead_moves_with_what_is_heard` |

The master file, whole graph, force-live track and render-ahead track
agree sample by sample in `automation_timing::offline_live_and_ahead_null`.
These tests step a 48 kHz engine in 128-frame device blocks with 512-frame
render-ahead blocks. The direct monitor test switches the route while
stopped and compares the ramp once the input fade has settled.

Buffer Guard renders the track's timeline early. A project envelope
change starts a new edition. The player can discard cached audio from
one device block plus its guard beyond the playhead, even when the
edited curve diverges later. The first changed sample and the first
discarded sample can therefore differ. Moving the endpoint at frame 16,000
after a point at 12,000 first changes sample 12,001 in both paths
(`automation_timing::a_point_edit_first_changes_the_same_sample_ahead_and_live`).

A hand on an ahead fader or insert starts a new edition on contact and
release. Each move updates the controller. During a drag, moves refresh
the short editing window at most every 100 ms on either clock. This keeps
the 25 ms editing depth active through a continuous ride. The held fader
first changed the output after 272 frames with these settings. The test
allows 25 ms plus one device block. A generated 100-track, three-second
ride checks print changes and underruns without a physical device.
The release null-device run recorded 29 print changes for 375 moves,
zero additional xruns, zero missed block deadlines and zero underruns.
Run on a quiet machine with
`cargo test --release -p studio-engine --lib a_ride_on_the_null_device -- --ignored --nocapture`.

For writing, an explicit `at` supplies the position. Otherwise the
control side samples the audio clock, subtracts the current mix delay
and resolves the loop position. This uses one mix delay for the song.
Per-path callback timestamps and queue drop accounting remain unverified.

## Two people on one envelope (#1126)

How the shared document (`loro-project`) merges an envelope two people
edit at once. Each point is a record of its own (`<envelope>/<point>`),
one field per fact:

| Rule | Holds | Test (`loro-project`, two copies of a document) |
|---|---|---|
| Concurrent adds both stay | when the two use different point ids: a client places points under its own range (`PointId::of_person`, `place_point`); `add_point`'s next free id is for one person (two people's `add_point` at once can pick the same id, and one is lost) | `two_people::concurrent_point_adds_both_stay` |
| A delete beats a concurrent move | yes | `two_people::a_delete_beats_a_move` |
| Two moves of one point keep each one's latest field | yes (time from one, value from the other) | `two_people::two_moves_of_one_point_keep_each_ones_change` |
| Two write passes over overlapping spans never interleave | The later pass in document order owns the overlap. Each pass records its span and its own point IDs. Undoing the winner reveals the other pass. Interpolation at the cut still follows the surviving points. | `loro-project` two_people |
| A touch is held: a second person's begin on it is refused | yes, as `Held` (one writer); who holds it (`Held { by }`) waits on presence (#930) | `automation-writing-conformance::one_hand_at_a_time` |
| One undo step per pass, drag, typed value or bulk edit | yes: each is one action | `automation-conformance`, `automation-writer` |
| A snapshot recall onto an automated parameter is refused per parameter (`Automated`), or written in with `write: true` | not here: the mix snapshots' (#908) | — |

## Modulation on top of it (#1124)

What an effect hears of a parameter is `clamp(base + Σ depth · source)`, all
from 0 to 1 of its range. The **base** is automation's: the envelope, a hand's
hold over it, or what the control is set to. The **sum** is modulation's: the
routes kept on the effect's own block (`parameter-modulation`,
`set_modulation`), so they go along with a preset and never into an envelope.
Both meet in the effect's slot (`effect-slot`, `Lanes::swung`), on every
frame; a hosted plug-in is told in its usual steps.

- A wave or a drawn pattern is a function of the song's place (its seconds, or
  its beats through the tempo map), so a seek and a render hear the same.
  Stopped, it goes on by the engine's own frames. A follower listens to the
  effect's input or to its sidechain, which any effect then has.
- A route's depth is a parameter too (`modulation/<id>` on the block): an
  envelope or another route can move it. One that would move itself is refused.
- A chain's macro knob takes an envelope (`macro/<n>` on the track or the
  master). It plays what turning the knob would set, on every effect in it.
- `bake_modulation` writes the sum over a stretch as points and switches those
  routes off.
- `Engine::rings_on` says where each swung parameter is and how far it swings.

Not here: routes on a strip's own fader or pan, notes and controllers as
sources, and the pages that show routes (Signal, #996).
