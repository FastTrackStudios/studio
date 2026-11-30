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
