# Studio on the web

Shared notes for the web port's parallel work. Each part keeps its own
section; the interfaces between parts are written here first. The plan:
`/run/media/Development/tmp/studio-web-plan.md`.

- **The web app shell** (`apps/studio-web`, branch `rw/web-app`): its section.
- **The web audio engine** (branch `rw/web-audio`): its section.
- **Signal** (branch `rw/web-signal`): below.

## Signal

Signal on the web is two things, loaded only when Signal's tab is opened
(a listener never loads it), and a rig only when the user presses Load:

1. **A controller**: Signal's pages (Perform sidebar with profiles and
   setlists, Switches, Macros, Browser: `signal-live-view`) driving a rig
   through `LiveRig`. The rig may be in this browser (2) or on the machine
   holding the Signal role (`docs/devices-and-modes.md`).
2. **A rig in the browser**: the profile's patches run in an AudioWorklet,
   the same DSP as the desktop engine.

| Piece | Where |
|---|---|
| The rig in wasm: the registry's browser half, the patches run a block at a time, the module's exports | `apps/signal-web` (assembly; `cdylib`) |
| The worklet processor, the module wrapper, the page side | `apps/signal-web/js/` |
| The controller: `LiveRig` over messages (`Command`), state mirrored | `features/signal/performance/signal-rig-link` |
| The pages, building for wasm (the routing grid in the DOM there, the tuner without a thread) | `features/signal/performance/signal-live-view` |

### Signal's processor (the interface the web audio engine mounts)

- **Module**: `signal_web.wasm`, built with
  `cargo build -p signal-web --target wasm32-unknown-unknown --release`.
  Plain exports, **no wasm-bindgen glue**: the worklet scope has no `fetch`,
  `TextDecoder` (Safari) or dynamic `import()`. `js/signal_module.js` wraps
  it (UTF-8 by hand, its few wasm-bindgen placeholder imports stubbed).
  ~7 MB unoptimized release; no `wasm-opt` yet.
- **Processor name**: `'signal-rig'`, registered by `js/signal_processor.js`
  (which imports `./signal_module.js` statically: serve both side by side).
- **Node options**:
  `{ numberOfInputs: 1, numberOfOutputs: 1, outputChannelCount: [2], channelCount: 1, channelCountMode: 'explicit', processorOptions: { wasm: <WebAssembly.Module> } }`.
  The page compiles the module once (`WebAssembly.compile`) and hands it
  over: no synchronous 7 MB compile on the audio thread.
- **Audio**: input 0 is the instrument (its first channel, mono, as a
  guitar or bass comes in); output 0 is the rig, stereo. 128 frames a call,
  any rate the context runs at. The engine connects it where the rig's
  track would be: a `MediaStreamAudioSourceNode` (getUserMedia) in, its
  mixer's input out. The web audio engine owns the context; Signal makes
  none when it is handed one (`SignalRig.create({ context })`).
- **Messages** on `node.port`, each answered `{ reply, value | error }`
  when it carries `reply`:
  - `{ asset: { path, bytes } }`: a file a block names (a NAM capture, a
    cabinet IR), fetched from Drive by the page. Transfer the buffer.
  - `{ command }`: a control call, the JSON of `signal_rig_link::Command`:
    `{ wanted: { rig } }` (the files to fetch), `{ load: { rig } }` (a
    profile or patches), `"unload"`, `{ play: "stack/patch" }`,
    `{ set: { patch, block, parameter, value } }`,
    `{ bypass: { patch, block, bypass } }`, `{ mute: bool }`,
    `{ replace: { id, chain } }`, `"state"`, `"heard"`.
  - `{ stats: true }`: `{ load, quanta, glitches }` (render time over audio
    time, a 1 s window; quanta skipped).
- **No SharedArrayBuffer needed**: control and audio share one wasm
  instance in the worklet's thread. Cross-origin isolation is not required
  for Signal (it is for the engine's streaming).

### Blocks that run in the browser

Every built-in a rig's blocks use, made as `studio-engine`'s registry makes
them (`apps/signal-web/src/effects.rs` ports it; `tests/null.rs` holds each
to the native engine's output, bit for bit natively, and `js/test/null.mjs`
holds the wasm build to it):

reverb · delay · eq · comp · gate · limiter · saturation · modulation ·
pitch · unison · transient · drum-trigger · nam (captures from bytes) ·
amp-sim (a capture and a cabinet IR, from bytes) · gain · drive · Signal's
chain blocks (`cab` IR, `sample`, a block with an algorithm, a `signal`
chain).

Not in a browser: third-party plug-ins (CLAP/VST3/AU), mic-modeling (its
models are private files in a folder), instruments (synth, sampler, guide;
a rig's blocks take sound). A rig naming one is refused, the block named.
A capture the page didn't fetch passes its sound through, as natively.

### Browser limits found

- **Input latency** isn't reported by any browser (`MediaStreamTrack`
  settings' `latency` at best echoes what was asked). Output latency is
  `ctx.baseLatency + ctx.outputLatency` (Chrome reports both; Safari has
  no `outputLatency`; Firefox reports `outputLatency`).
- **getUserMedia** must turn voice processing off
  (`echoCancellation`, `noiseSuppression`, `autoGainControl: false`) or a
  guitar is gated and compressed. Safari ignores `latency` and may still
  apply its own processing on some inputs (**guess**, check on a Mac).
- **Worklet scope**: Safari and Firefox have no `performance` there (the
  load meter falls back to `Date.now`, 1 ms steps); Safari has no
  `TextEncoder`/`TextDecoder` there (the wrapper needs neither).
- **One thread**: a heavy capture runs on the audio thread alone. Old
  Studio moved NAM models to Web Workers over SharedArrayBuffer when they
  didn't fit; not ported yet.
