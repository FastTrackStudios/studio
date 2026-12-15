# audio-device

The audio device contract: open an output and be called once per block
(`AudioDevice`, `Callback`, `Status`), and which output to open
(`OutputChoice`, changed by `OutputAction`; old `SESSION_AUDIO_DEVICE`).

## Wiring (the output choice)

- **State**: `OutputChoice` is this device's setting, kept with the
  engine's settings for every song: never in the project document or
  synced. When `choose_output` or `choose_input` changes it, the engine
  opens the device again.
- **Actions** (contract `audio_output`): `ChooseOutput "choose_output"
  Changes`, and `ChooseInput "choose_input" Changes`, the device tracks
  record from (no undo step: not a document change).
- How the callback kept up is a reading: `performance-meter`'s `AudioHealth`.
