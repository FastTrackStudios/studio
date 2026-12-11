# song-chart

The song's chart as document state (its Keyflow text), and the values its
reads give: `ChartSummary` (old `SESSION_CHART`), `ChartPlace`/`place_at`
(old `SESSION_CHART_AT`), `ChartApplied` (old `CHART_APPLY`'s answer).

## Wiring

- **State**: `SongChart { text }` in the project document (a text value in
  `loro-project`; Loro text so two people typing merge), synced.
- **`.session`**: a `chart` section holding the text verbatim (a heredoc),
  absent when there's none.
- **Actions** (contract `song_chart`): `SetChart "set_chart" Changes`,
  `ClearChart "clear_chart" Changes`. Laying a chart over the song
  (`CHART_APPLY`) is `set_chart` with, in the same step, the tempo map
  (`tempo.replace_tempo_map`), the sections (`marker.add_region`,
  `marker.remove_region`) and the guide's click, count and cue items
  (`item.add_item`/`item.remove_item`), all worked out by an implementation
  on `keyflow-lang`/`chord-chart`, which also refuses text that doesn't parse.
- **Reads** (proposed, in `actions`' `ReadAction`): `GetChart "get_chart"
  Reads` answering `ChartSummary`, `GetChartAt "get_chart_at" Reads` (`at`)
  answering `ChartPlace`.
