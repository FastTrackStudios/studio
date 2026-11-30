# performance-meter

The engine's readings as values: the performance meter (`PerformanceMeter`,
old `SESSION_PERF`) with its sort and limit (`tracks_by`), and the audio
health (`AudioHealth`, old `SESSION_AUDIO` and `engine_status`). No
actions: nobody changes them.

## Wiring

- **State**: none in the document. The engine measures them (twice a
  second) and keeps the latest; they're never saved or synced.
- **Reads** (proposed, in `actions`' `ReadAction`): `GetPerformance
  "get_performance" Reads` (`sort: TrackSort`, `limit`) answering
  `PerformanceMeter`, `GetAudioHealth "get_audio_health" Reads` answering
  `Option<AudioHealth>` (none before the device has played).
- Every metric behind them stays named in `telemetry::metric`.
