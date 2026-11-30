# song-key

The song's key as document state: its key changes (`SongKey`), and changing
the whole song's key by the nearer interval (`change_song_key`, old
`SONG_KEY`). `interval` and `plan` are the pure part: −5…+6 semitones, and
which tracks are pitched (not percussion, click, count, guide or markup).

## Wiring

- **State**: `SongKey` in the project document (`loro-project`: a list of
  `{at, root, minor, sharps}`), synced and undone with the song.
- **`.session`**: a `key` section, one line per change: `key <at> <root
  name> <major|minor>` (`Key::root_name` spells it; `sharps` is the
  spelling), in time order.
- **Actions** (contract `song_key`): `SetKeyChange "set_key_change" Changes`,
  `RemoveKeyChange "remove_key_change" Changes`, `ChangeSongKey
  "change_song_key" Changes`. `change_song_key` runs in one step with
  `item.set_pitch` (each item of `plan(..).pitched`, pitch + `interval`) and
  `song_chart.set_chart` (the chart transposed by chord-chart's
  `transpose_source`).
- **Deps**: `song-key` in `project` (and `actions`).
