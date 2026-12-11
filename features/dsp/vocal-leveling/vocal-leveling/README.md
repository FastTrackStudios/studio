# vocal-leveling

The vocal leveler as the song keeps it: each leveled item's four stage
curves (de-ess, de-breath, ride, gate), each leveled track's dials and
whether its lanes are expanded, the gain they play (`Leveler::gain_db_at`),
and the request/answer of leveling (`LevelRequest`, `Leveled`). The
analysis is `vocal-leveling-dsp`'s.

## Wiring

- **State**: `VocalLevelers` in the project document, by track, each with
  its dials, `expanded` and its leveled items by item id. A removed track or
  item takes its leveler/curves with it (`project` drops them as it drops a
  track's envelopes).
- **`.session`**: a `levelers` section: per track `leveler <track> expanded=<bool>`
  and four `dial <stage> on=<bool> amount=<percent>` lines; per item
  `leveled <item> origin=<s>` with `curve <stage> t:db[:hold] …` lines and
  `bypass <stage>…`.
- **Actions** (contract `vocal_leveling`): `SetLeveledItem
  "set_leveled_item" Changes`, `RemoveLeveledItem "remove_leveled_item"
  Changes`, `SetLevelerStage "set_leveler_stage" Changes`,
  `SetLevelerExpanded "set_leveler_expanded" Changes`, `RemoveLeveler
  "remove_leveler" Changes`. Each runs in one step with
  `automation.write_points` on the item's `item_volume` envelope: the
  item's volume is `gain_db_at` sampled at the curves' points.
- **Deps**: `vocal-leveling` in `project`.
