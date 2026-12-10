# Studio on the web

Shared notes for the web port's parallel work. Each part keeps its own
section; the interfaces between parts are written here first. The plan:
`/run/media/Development/tmp/studio-web-plan.md`.

- **The web app shell** (`apps/studio-web`, branch `rw/web-app`): its section.
- **The web audio engine** (branch `rw/web-audio`): its section.
- **Signal** (branch `rw/web-signal`): below.

## The web audio engine

**Status:** the web engine plays the fixture multitrack session in
Chromium, bit for bit against the desktop engine's render (offline), with
its media from plain range requests or through Drive's signed URLs. Live,
it streams, seeks, loops and mutes, follows another device's transport over
a WebSocket (Synced/Follow), and hears the page's sound (a Signal rig, a
microphone) through armed tracks.

### Serving (what the VPS must send)

Send these on **every** response from the app's origin, including the
proxied `/studio/api`:

| Header | Value | Why |
|---|---|---|
| `Cross-Origin-Opener-Policy` | `same-origin` | `SharedArrayBuffer` (the engine's shared playhead; later, threaded wasm) |
| `Cross-Origin-Embedder-Policy` | `require-corp` (or `credentialless`) | the same |
| `Cross-Origin-Resource-Policy` | `same-origin` | same-origin media and modules pass COEP |
| `Accept-Ranges` | `bytes`, and answer `Range` with `206` | the decoders read media a chunk at a time |
| `Content-Type` for `.wasm` | `application/wasm` | `WebAssembly.compileStreaming` |

Drive's node sends all of this for `/studio/api` (Drive's `docs/web.md`).
`web/engine/test/serve.mjs` does it too, and the tests use it. Without isolation, everything still plays. Only
`engine.playhead()` falls back to the last port report (about every 21 ms).

### Data access (shared: web app + web audio)

Every byte a web Studio reads goes through one small interface. Pages,
charts and the engine all read through it, and so do the decoders, which
run in a Worker and need plain data.

```text
media (JS, on the page)                                → web/engine/js/studio-engine.js
  prepare(ids)?   async, before load: e.g. sign each file
  access()        plain data, sent to the decoder workers:
    { kind: 'http', base }   HttpRangeMedia(base): Range on base + id → 206           (the fixture)
    { kind: 'urls', urls }   DriveMedia({ api, space, source }): Range on urls[id] → 206   (Drive)
  a media id = an audio item's `source`
```

- **Drive:** `DriveMedia` signs each file once with
  `POST /studio/api/media/sign?space=ORG` (`{hash}` or `{location, path}`:
  `source(id)` turns an item's `source` into that body, `{hash}` by
  default), with the page's sign-in (the `drive_token` cookie, or `token`
  as a bearer). The decoders then range-read `/studio/api/m/{token}` on the
  app's own origin and need no token. URLs are signed again on a `load`
  within 5 minutes of expiring. Drive owns S3/R2; Studio never talks to
  object storage. **Open:** how an item's `source` names its proxy (a
  BLAKE3 hash, or a location and path). The web app decides, with Drive.
- **Fixture:** `HttpRangeMedia(base)`: plain range requests under a base
  URL, as any static server answers them.
- **Documents** (setlists, the session's `ProjectState`) are the web app's:
  the engine takes the project as JSON (`{"load": <ProjectState>}`). Who
  fetches it, and how edits sync back (session documents), is the app's
  side of the contract.

### The web engine (web audio)

```text
page (main thread)                 Workers (2)                    AudioWorklet (audio thread)
 StudioEngine ── describe/chunk ──▶ decoder-worker.js             engine-processor.js
   load(project) ◀── described ───   range fetch + WAV decode      studio-web-engine.wasm
   play/stop/seek/loop/tempo/act      (resample to the engine)     ├ graph-engine (no workers)
   onReport / playhead() ◀───────────────────── report ─────────── ├ transport, click, faders, sends, meters
        │◀────────────── wants [id, chunk] ─────────────────────── ├ audio item players (media::Window)
        └──────── land (chunk, transferred) ──────────────────────▶ └ WebMedia: chunks → windows
```

- **Crate:** `apps/studio-web-engine` (assembly). It is the desktop's playback
  path wired the same way:
  - `project-graph` describes the graph and `graph-engine` runs it;
  - the transport, the click, each track's trim, pre-FX and fader, its
    sends, the meters, and an `audio-item-player` per track.
  - each armed, monitored track's input (`device-input`, as the desktop
    makes it), fed by the worklet's 8 input channels;
  - Synced/Follow (`src/follow.rs`): `transport-sync`'s clock estimator and
    follower, against the engine's own clock (frames rendered).
  - Effects are passed by (on the web, a rig is Signal's, below). MIDI,
    lighting and video items are not made yet.
- **The module:** `web/engine/build.sh` builds `dist/studio-web-engine.wasm`
  with no imports, so the worklet instantiates it with `{}` and needs no
  wasm-bindgen glue. The build runs in its own workspace (`web/engine/`),
  with a copy of architect made wasm-safe by `web/engine/architect-wasm.patch`:
  - no state-pump thread (state is published in place);
  - no `Instant` (blocks run untimed);
  - `web-time` (transport-sync's clock on wasm) shimmed by a clock that never
    moves (`web/engine/shims/web-time`): the engine never reads it.

  The first two panic on `wasm32-unknown-unknown`. **Asked of architect:** take the
  patch. Then the `[patch]` and the separate workspace can go.
- **Media:** every file streams. `WebMedia` keeps decoded chunks of 16,384
  frames, at most 32 per file. A window's read that misses a chunk asks for
  it, and every read also asks for the three chunks after it. The page
  fetches and decodes those, then lands them. A chunk that arrives late
  plays as silence and counts an underrun, as a slow disk does on the
  desktop.
- **Commands:** `{"transport": TransportAction}`, `{"project": ProjectAction}`
  (any edit the desktop's project takes: mixer, items, tracks, routing,
  tempo), `{"load": ProjectState}`, `{"clock": {sent, there, answered, received}}`,
  `{"follow": {seconds, at_micros, playing, rate} | null}`.
- **Signal's rig in the graph:** the page makes the rig in the engine's
  context and mounts it where its track would be:

  ```js
  const rig = await SignalRig.create({ base: '/signal/', context: engine.context, connect: false });
  await rig.useInput('mic');
  engine.mountSignal(rig, 2);   // the rig's output into input channel 2
  ```

  A track whose strip has `input: {audio: {channel: 2}}`, armed, with
  monitoring on (or auto while stopped), hears the rig through its fader,
  sends and routing, as on the desktop. `engine.input(ch)` is the same
  door for any AudioNode. An input channel is one channel, as the desktop's
  is, so a stereo rig is mixed to mono there. **Left:** stereo inputs (a
  pair of channels per track).
- **The show link (Synced/Follow):** `engine.follow(url)` opens a WebSocket
  (`ShowLink`). `link.close()` lets go. The messages, as JSON text:

  | Direction | Message | Meaning |
  |---|---|---|
  | page → show | `{type:'ping', t1}` | 10 a second. `t1`: the engine's clock (the context's time), µs |
  | show → page | `{type:'pong', t1, t2, t3}` | `t2`, `t3`: the show's clock on receipt and on reply, µs |
  | show → page | `{type:'position', seconds, at_micros, playing, rate}` | the leader's transport: at `seconds` when the show's clock read `at_micros` |

  The relay (the Tracks holder, through Drive's node or the app's server)
  answers pings in the show's clock and forwards the leader's position.
  Who runs it is the web app's and Drive's to settle. `serve.mjs` has a
  fake one (`/show`, its clock 7 s off) for the test.
- **Mounting in apps/studio-web:** serve `web/engine/dist/` and
  `import { StudioEngine, HttpRangeMedia } from '/engine/studio-engine.js'`
  (or call it through `wasm_bindgen(module = …)` from Rust). Use
`DriveMedia` in place of `HttpRangeMedia` for Drive. Load it only when
  the Session's mode needs sound (Synced / Follow / Full). A listener who
  only reads charts never fetches it.

### The arrangement and the mixer (web audio)

The desktop's own views, the same code: `timeline-view` (the arrangement,
its editing included) and `mixer-view` build for `wasm32` and run under
dioxus-web.

- **Where they paint:** each Blitz widget is drawn into a `<canvas>` by
  `features/ui/kit/web-canvas`, which `arrangement-canvas` and `mixer-canvas`
  use on wasm32 in place of their `<object>`s (old Studio's `web_canvas`,
  #701). That means the arrangement's three layers (the lanes, the track
  panel, what moves) and the mixer's strips. Each is painted every animation
  frame, at the canvas's size in device pixels, on the CPU (vello_cpu), and
  only when its scene changed.
- **Gestures:** the views' gestures are DOM handlers around the canvases
  (the widgets take no events). dioxus-web runs them as they are, so moving
  and trimming items, the edit cursor, selection, the wheel and keys work as
  on the desktop.
- **To build for wasm32:** what web-canvas brings in. That is uuid `js`,
  getrandom `wasm_js` (0.3) and `js` (0.2) for Frame's documents, and wgpu
  `webgl` (Frame reads `wgpu::naga`). A wasm app gets these by depending on
  `timeline-view` / `mixer-view`, with nothing of its own.
- **Mounting in apps/studio-web:** render view-shell's `Shell` (or the
  views' own components) with a `view_shell::Host` in context, as
  `features/ui/kit/web-canvas/examples/views.rs` does. Its `Source` is the
  session: a `view_fixtures::Desk` in the example, the app's session
  document in Studio.
- **Building the example:** `dx build --platform web -p web-canvas --example views --release`.
  It needs wasm-bindgen 0.2.127 (the lock's). A newer `wasm-bindgen` on
  PATH stops dx, so leave it off PATH and dx fetches its own.
- **Left:** GPU painting (vello_gpu on WebGL2, as old Studio did) where the
  CPU is too slow for a big session; the instanced items (wgpu) on WebGL2;
  waveforms from Drive's peaks (`Host::with_peaks`).

#### Tests

```sh
cargo test -p studio-web-engine     # natively: null against the desktop engine, streaming, mixer, inputs, follow
web/engine/build.sh                 # the module
cargo run -p studio-web-engine --example fixture -- web/engine/dist/fixture   # into an empty folder
cargo build -p signal-web --target wasm32-unknown-unknown --release   # Signal's module, for the rig test
node web/engine/test/run.mjs        # Chromium headless: offline null (HTTP and Drive), input, Signal's rig, follow, live transport
node web/engine/test/run.mjs --shot 'views/?view=arrangement' arrangement.png --size 1600x900   # the views page, shot
node web/engine/test/run.mjs --shot 'views/?view=mixer' mixer.png --size 1600x900
```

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
  About 7 MB (release, no `wasm-opt` yet). wasm32 builds with `+simd128`
  (`.cargo/config.toml`): every browser since 2023 (Safari 16.4).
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

### Mounting Signal's pages (for `apps/studio-web`)

On the page (Dioxus on the main thread), when Signal's tab is opened:

1. `SignalRig.create({ base, context })` (`js/signal_rig.js`): compiles the
   module, adds the worklet, makes the node. Nothing heavier loads until
   Load.
2. On Load: `rig.useInput('mic')`, then `rig.load(profile, fetchBytes)`,
   where `fetchBytes(path)` fetches each capture or IR the profile names
   from Drive (paths as the profile has them).
3. Rust side: `signal_rig_link::LinkedRig::new(&profile.rig_patches(), rate,
   Arc::new(signal_rig_link::builtin_parameters))` is the `LiveRig` handed
   to `signal_live_view::Live::new`; a ~30 Hz task posts
   `linked.take_outgoing()` to the node (`{ command }` each) and feeds the
   replies back (`heard_state` for `"state"`, `heard_frames` for
   `"heard"`). The main thread never links the DSP: only
   `signal-rig-link` and the effect contracts.
4. As a controller of another machine's rig, the same `LinkedRig`, its
   commands carried to the Signal holder instead (a carrier to that
   machine: not built yet, `docs/devices-and-modes.md` §6).

`Live::new` also needs a `ProfileDocument` (the session's) and `RigFiles`
(presets and captures: Drive's, to write for the web).

### Numbers (2026-12-09, Ryzen 9 9950X3D, Chrome 153 headless, node 24)

Per 128-frame quantum at 48 kHz (2667 µs): `node js/test/bench.mjs`,
a standard WaveNet capture (NAM A1, 16 channels):

| Rig | mean | p99 |
|---|---|---|
| the capture alone | 127–142 µs (4.8–5.3%) | 190–272 µs |
| the starter's scene (gate, comp, capture, EQ, limiter) | 243 µs (9.1%) | 466 µs |
| the scene with delay and reverb | 442 µs (16.6%) | 615 µs |

Before the fixes the capture alone was 3765 µs (141%: it could not play).
`valverig-nam` fused with a software `fmaf` on wasm (22× of it), and
`+simd128` gave another 5×. In the browser's worklet
(`js/test/browser.html`, offline), the worklet's own load meter read 6.7%
for the capture and 9.4% for the profile, with no glitches.

**Latency**: the rig adds none of its own (it runs inside the 128-frame
quantum, 2.7 ms at 48 kHz). What the player hears late by is the browser's:
`ctx.baseLatency + ctx.outputLatency` plus the input's, which no browser
reports. **Not measured on hardware yet**: headless Chromium here has only
a fake audio sink (it reports base 42.7 ms / output 128 ms for
`interactive`, 10 / 40 ms for `balanced`: the sink's numbers, not a
device's). `js/demo.html` shows `rig.latency()` live; measure with a
loopback cable on the owner's interface. Expect tens of ms (**guess**):
enough for practice, likely too much for monitoring on stage, where a
native Signal machine with the browser as controller is the setup.

### Open: layout rule 8

`apps/signal-web` is a second assembly over the effect engines
(`reverb-engine`, `nam-engine`, …): editing one of them now recompiles four
crates (engine, studio, studio-engine, signal-web), one over
`impl-recompile-limit` (3). Any browser build of the engines will do this.
The owner decides: raise the limit, count wasm-only assemblies apart, or
move the registry into a shared crate both assemblies use.

### Blocks that run in the browser

Every built-in a rig's blocks use, made as `studio-engine`'s registry makes
them (`apps/signal-web/src/effects.rs` ports it).
`apps/studio-engine/tests/web_fixtures.rs` renders each through the
desktop engine's own rig, and `apps/signal-web/scripts/test.sh` holds the
wasm build to those renders, in node and in headless Chromium's worklet:
17 of 20 cases bit for bit; the three with NAM within -115 dBFS (fused
on x86 against unfused in wasm). The ported registry itself was bit for
bit natively with studio-engine's when it was written.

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
- **One thread**: the whole rig runs on the audio thread. A standard
  capture fits (5%); a rig of two amps in parallel or a slow phone may not.
  Old Studio moved NAM models to Web Workers over SharedArrayBuffer when
  they didn't fit (that needs cross-origin isolation); not ported yet.
- **Tested in Chromium only.** Firefox and Safari: by reading their worklet
  scopes; not run.
