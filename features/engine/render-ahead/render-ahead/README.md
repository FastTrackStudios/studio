# render-ahead

Whether the engine renders the tracks nobody plays live ahead of the
playhead and how far (`RenderAhead`: this device's setting), and which
tracks the song keeps live always (`LiveTracks`: document state).

## Wiring

- **`RenderAhead`**: not in the project document or synced. The engine's
  own settings (beside the audio output choice); `set_render_ahead` changes
  it and, when it changed, the engine opens the audio device again.
- **`LiveTracks`**: in the project document, a set of track ids; a removed
  track leaves it (`LiveTracks::retain`). `.session`: a `live = true` field
  on the track's line (or a `live` section listing track ids).
- **Actions**: contract `render_ahead`: `SetRenderAhead
  "set_render_ahead" Changes` (not a document change: no undo step);
  contract `live_tracks`: `SetTrackRenderLive "set_track_render_live"
  Changes`.
- **Deps**: `render-ahead` in `project` (for `LiveTracks`) and in the
  engine's assembly (for `RenderAhead`).
