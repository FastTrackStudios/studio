# studio-web-engine

**Web audio engine** (an assembly, not an app). Current, partial.

Studio's playback engine for a browser: the project's graph run in an AudioWorklet, with the same transport, click, per-track players, trims, faders, sends and meters as the desktop. Not made yet: effects, MIDI, lighting and video items, inputs (`src/lib.rs` lists them).

- Build: `just web-engine` (`web/engine/build.sh`, wasm for the worklet; `rlib` for native tests).
- Used by: the Session and Studio web pages, which load it from `engine/` for the modes that hear (Synced · Follow · Full).
