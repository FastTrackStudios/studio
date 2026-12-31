# Studio on the web

Shared notes for the web port's parallel work. Each part keeps its own
section; the interfaces between parts are written here first. The plan:
`/run/media/Development/tmp/studio-web-plan.md`.

- **The web app shell** (`apps/studio-web`, branch `rw/web-app`): below.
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
  object storage.
- **An item's `source`** (proposed to Drive, built): the path of its
  media from the song's folder, as the desktop writes it
  (`Media/drums.wav`, the proxy the desktop renders there). Loading a
  session, the page names each item's media by its Drive tree path
  (`Studio/Songs/<song>/Media/drums.wav`: `engine::media_id`), and
  `DriveMedia`'s `source(id)` signs `{hash}`: the hash Drive lists for
  that tree file. With plain ranges (the made-up library) the id is the
  file's name under the media URL. Not `{location, path}`: that names an
  original in an indexed folder (tier C), which the web doesn't play.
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

- **Crate:** `apps/studio-web/engine-assembly` (assembly). It is the desktop's playback
  path wired the same way:
  - `project-graph` describes the graph and `graph-engine` runs it;
  - the transport, the click, each track's trim, pre-FX and fader, its
    sends, the meters, and an `audio-item-player` per track.
  - each armed, monitored track's input (`device-input`, as the desktop
    makes it), fed by the worklet's 8 input channels;
  - Synced/Follow (`src/follow.rs`): `transport-sync`'s clock estimator and
    follower, against the engine's own clock (frames rendered).
  - Plain insert chains run saturation, EQ, compressor, gate, limiter,
    modulation, delay and reverb with slot automation, wet level, bypass
    and latency compensation. External plug-ins and layered Signal chains
    pass through. Signal rigs use the separate worklet below. MIDI,
    lighting and video items are not made yet.
  - The saturation spectrum and MIDI learn use the desktop engine's local
    slot connection. The playback worklet reads saved settings without
    streaming analyzer data or controller messages to the page.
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

## The web app shell (`apps/studio-web`)

Studio's own pages in a browser: the same Launcher (Home, Sessions,
Setlists, a setlist's Overview, Teams, Chart and Lyrics, the tab sets
and the foot) that the phone and the desktop draw, from the same crates,
in Dioxus on the web. Its files come from Drive. Where the set is playing
comes from whatever plays it.

```
 Browser, next.fasttrackstudio.app/studio/  (apps/studio-web, dioxus-web)
   ├─ Launcher pages ── launcher-view / launcher-model (as on the phone)
   ├─ the set's files ── setlist-files' store over MemoryFiles
   │                     └─ DriveAccess ── web-drive-access ── HTTP ──────────┐
   ├─ Chart, Lyrics, progress ── a ShowPlayer (ClockPlayer · web audio engine │
   │                             · RemotePlayer: another device)             │
   ├─ Session, Mixer ── view-shell's Shell (web-canvas) over the song's session│
   ├─ the engine (Synced/Follow/Full) ── StudioEngine + DriveMedia, /engine/  │
   ├─ Signal's tab ── signal-live-view over a LinkedRig ── the worklet's port │
   └─ Ignition's stage ── its own page in a frame (stage/): stage-3d on      │
                          WebGPU, Ignition's engine, Luau                    │
                                                                             │
 Drive (the VPS, same origin, /studio/api) ◄─────────────────────────────────┘
```

### Building and serving

In the dev shell (dx 0.8.0-alpha.3, wasm-bindgen, wasm-opt and a C
toolchain for wasm, from devenv-fleet's `dioxus` module):

```sh
just bundle-web   # Signal's rig and the engine beside the page, then dx bundle --release
just web-serve    # dx serve: the made-up library, hot reload
just web-check    # the headless browser check (tests/web/check.mjs)
just web-check-drive  # the same against a throwaway Drive node (tests/web/drive-fixture.sh)
```

`dx bundle` writes `target/dx/studio-web/release/web/public/`: the page,
its wasm (wasm-opt `z`, a brotli copy beside each of its files:
`apps/studio-web/Dioxus.toml`; `signal/` and `engine/` aren't
precompressed), `signal/` (Signal's rig, `just web-signal`) and `engine/`
(the web audio engine, `just web-engine`). The page's `base_path` is `studio`: the deploy serves
that folder at `/studio/`, every path that isn't a file answered with
`index.html` (a share link's `/studio/s/<org>/<token>`, the sign-in's
`/studio/auth/callback`), with a `config.json` beside it:

```json
{ "drive": "/studio/api", "callback": "/studio/auth/callback" }
```

(`callback` is that by default.) With no `config.json`, or with
`?fixture`, the page shows the made-up library: keyflow's own fixture
charts as three songs, one setlist, a made-up lineup and a share link
(`/studio/s/made-up/sunday-view?fixture`). It needs no server: that is
the harness and the headless check.

**Headers**: `Cross-Origin-Opener-Policy: same-origin` and
`Cross-Origin-Embedder-Policy: require-corp` on every page (the audio
engine's shared memory), as Drive's `docs/web.md` sets them. Drive's API
is on the same origin, so its answers need no CORP header.

**Sizes** (2026-12-09, `just bundle-web`): see "The page in chunks"
below for the split and its numbers. Before the split, one file:

| File | Raw | Brotli | Gzip -9 |
|---|---|---|---|
| the page's wasm (everything) | 33.5 MB | 10.2 MB | 14.0 MB |
| its JS glue | 65 KB | 13 KB | 15 KB |
| `signal/signal_web.wasm` (the rig; fetched only on Load) | 6.9 MB | | 2.1 MB |
| `engine/studio-web-engine.wasm` (fetched only in a mode that hears) | 6.6 MB | | 1.9 MB |

### The page in chunks (`src/split.rs`)

`just bundle-web` builds with the `split` feature and `dx bundle
--wasm-split` (dx makes the release profile `lto = true`, `debug = true`
for it; wasm-opt strips the names after). The first download is the
shell, Home, Overview, Teams, Chart, Lyrics and Drive's client. Each tab set
below is its own `.wasm` under `assets/`, fetched the first time one of
its tabs opens:

| Chunk | Tabs | Holds |
|---|---|---|
| `session` | Session, Mixer, Editor, FX | view-shell, timeline-view, mixer-view, Frame, web-canvas |
| `signal` | Signal, Switches, Macros, Browser | signal-live-view's pages, the rig's link |
| `ignition` | every `Tab::is_lights` tab, Realtime | the lighting pages (`ignition-pages`), their settings, the stage. The Ignition web app isn't split: its window (`lights::IgnitionWindow`) is the family's, as the desktop's |

The audio engine (`engine/`) and Signal's rig (`signal/signal_web.wasm`)
were already their own files, fetched only in a mode that hears and on
Load. `tests/web/check.mjs` checks that Home and Chart fetch no chunk
and that each tab set's chunk arrives when its tab opens
(`data-chunk-<name>` on the page's root once it's in).

Sizes (2026-12-09, `just bundle-web`; brotli is the `.br` dx writes):

| File | Raw | Brotli | Gzip -9 |
|---|---|---|---|
| **first download** before: the page's wasm, everything | 33.5 MB | 10.2 MB | 14.0 MB |
| **first download** now: the page's wasm | 21.2 MB | 6.03 MB | 8.42 MB |
| its JS glue (both) | 70 KB | 14 KB | 16 KB |
| `session` chunk | 9.20 MB | 2.49 MB | 3.49 MB |
| `ignition` chunk | 1.58 MB | 328 KB | 442 KB |
| `LazyIgnitionStage` (the stage's frame: `#[component(lazy)] IgnitionStage` in `lights.rs`) | 7 KB | 4 KB | 4 KB |
| `signal` chunk | 585 KB | 152 KB | 188 KB |
| the loader's shared chunk (`chunk_0_split`) and each chunk's stub | < 1 KB | | |

The first download is 41% smaller (brotli). What it still carries is
mostly the Chart: the engraver with printpdf's layout, usvg and the
SMuFL font. Ignition's chunk holds the Lights pages and the stage's
frame; the stage itself (Bevy, Ignition's engine, Luau) is its own page
(`stage/`, apps/studio-web/stage-page), fetched by that frame, so it is in neither.

**The pattern, for a tab set's code** (Ignition's desk and busk
included): wasm-split moves into a chunk every function reachable
from that chunk's entry and from nowhere else.

1. The tab set has one component the app renders, its props a
   `#[component]` struct (`LightsTabProps`).
2. `split.rs` has a `Chunk` variant for it, an entry fn
   (`ignition_entry(props) -> Element`, which only mounts the component)
   and a loader: `wasm_split::lazy_loader!(extern "ignition" fn
   ignition_entry(props: LightsTabProps) -> Element)`.
3. `app.rs` renders `split::Split { chunk: Chunk::Ignition(props) }`,
   never the component itself. Anything the component calls (the stage,
   the busk, Luau) lands in its chunk as long as nothing on Home, Chart
   or Lyrics calls it too: code shared with the first download stays in
   it, and code two chunks share goes to a shared chunk fetched with
   either.
4. A new chunk: a `Chunk` variant, an entry, a loader with its own
   module name, a `data-chunk-<name>` check in `check.mjs`.

Without `split` (`dx serve`, native tests) each entry is a plain call.

**What keeps code in the first download** (found with a call-graph dump
of wasm-split's input): every wasm export is a root. printpdf 0.8.2
exports its JS API (`Pdf_*`) on every wasm build, and through it the
HTML layout, usvg and image decoders that Session's views share, so
`vendor/printpdf` gates that module behind a `wasm-api` feature
(`FTS-PATCH.md` there). LLVM also merges functions with identical
bodies: an entry merged with a closure the first download calls is
itself first-download code, so each entry marks its chunk first, which
keeps its body unique. A new export (a `#[wasm_bindgen]` fn, an
`#[export_name]`) in a crate a chunk uses has the same effect: check the
chunk sizes after adding one.

**dx's splitter, patched** (`nix/wasm-split-type-relocs.patch`, applied by
`nix/dx.nix`): wasm-split read a `call_indirect`'s type-index relocation as
a symbol index, so every indirect call of type N "called" symbol N. When a
chunk's entry export landed among the first symbols (it did, after an
unrelated change elsewhere), all code reached every chunk and the split
moved nothing, while every page still worked. `check.mjs` weighs each
chunk the page's JS names (over 100 KB each) so that shows as a failure.

**Data the first download keeps**: wasm-split zeroes, in the first
download, every piece of data only a chunk uses. wasm-ld merges string
sections, Rust's `format!` templates among them, and shares their
tails, so zeroing a chunk's template can empty the end of one the first
download uses: its `format!` then writes nothing (seen as "Studio
couldn't open: " with no reason). `apps/studio-web/build.rs` links the
split build at `-O0`, where wasm-ld merges no strings (the code is still
optimised by LTO), for this binary's link only.

### Opening a page

| URL (under `/studio/`) | Opens |
|---|---|
| `` | Sign in if nobody is; then Home, the org Drive names as `default` |
| `?org=<id>` | Home, that org |
| `s/<org>/<token>`, `?share=<org>/<token>` | the setlist a share link opens, at its level |
| `…&setlist=<name>&tab=<tab>&song=<n>` | a setlist's tab (`overview`, `teams`, `chart`, `lyrics`, `signal`, `ignition`, …), song `n` from 1 |
| `…&place=<Home, Sessions, Setlists, Shows, Rig>` | that place, if the app has it (`Signal` still names Rig); else Home (docs/apps.md) |
| `…&mode=<control, synced, follow, full>` | how much engine the page starts with (the Session page's switch changes it); Control, the default, fetches none. Ignition and Signal start Synced: nothing is fetched until Play. Ignition hears each song's reference alone, Signal what the set says (its tracks, or its reference), in the set's key |
| `…&follow=wss://…` | following the device that plays the set (Players) |
| `…&fixture` | the made-up library, whatever the deploy says |

The same words as the phone's launch arguments (`studio-ios`'s `opening`).

### Drive (`drive-access`)

The page reads Drive through the `drive-access` contract:
`DriveAccess`, spoken to Drive's API by `web-drive-access` and held in
memory by `drive-access-fake`. **The API is Drive's**, proposed in the
Drive repo's `docs/web.md` (branch `web/drive-server`); the two pages are
kept in step. What the page uses of it:

| `DriveAccess` | Drive's route (base `/studio/api`) |
|---|---|
| `session()` | `GET /orgs`: `{signed_in, who, orgs, default, auth:{issuer, client_id}}` |
| `list(org, folder)` | `GET /tree?space=ORG&path=FOLDER`: one level, each entry's `logical` path, `dir`, `size`, `hash` |
| `read`, `range` | `GET /tree/file?space=ORG&path=…`, `Range: bytes=a-b` (416 reads as empty) |
| `media_url(org, hash)` | `POST /media/sign?space=ORG` `{"hash"}` → `{url: "/m/TOKEN", expires}`; the page gets `/studio/api/m/TOKEN`, streamed by `<audio>` or a worker with no token |
| `subscribe(org, folder)` | signed in: the org's tree document `{org}/drive:files` over `/sync` (`drive-client`), each change from any device told; a share link: `/tree` listed again every 5 s |
| `write(org, path, bytes, base)` | `PUT /blobs/{hash}` (BLAKE3), then the file's `size`/`hash` set in `{org}/drive:files` over `/sync` (`web-drive-access::tree`) |
| `open_share(link)` | `GET /s/{space}/{token}/grant`; the link's files then read by `GET /s/{space}/{token}/file?part=&path=` |
| `comments(link, path)`, `comment(…)` | `GET`, `POST /s/{space}/{token}/comments` |
| `projects(org)` | the org's registry document `{org}/drive:space` over `/sync`, read with Drive's `drive_files::projects::projects`: each project's id, name, kind (schema.org: `MusicEvent`, `MusicRecording`…), created, its tree parts (`location` `drive`) and linked documents |
| `create_project(org, name, kind, parts)`, `set_parts(org, project, parts)` | `{org}/drive:space` over `/sync`: `add_project`, then a part per tree folder (`add_part`, location `drive`, labelled by the folder's name); `set_parts` removes the tree parts not named and adds the new ones, the kept ones keep their ids |
| `link_doc(org, project, doc, on)` | `{org}/drive:space` over `/sync`: `link_doc` |
| `create_share(org, request)` | `{org}/drive:space` over `/sync`: `add_share_grant` with a random UUID token (`getrandom`: the browser's `crypto.getRandomValues`), its level, person, kinds, download and expiry (Drive keeps ms; the contract says seconds) |
| `shares(org, project)`, `remove_share(org, token)` | `{org}/drive:space` over `/sync`: `shares` (newest first), `remove_share` |

**Sign-in** (`web-drive-access::sign_in`, ported from Drive's own web
app): fts-auth (`auth.fasttrackstudio.app`) with PKCE, the `drive`
client, back to `https://next.fasttrackstudio.app/studio/auth/callback`.
The tokens are kept under Drive's app's `localStorage` key and its
`drive_token` cookie, so one sign-in on the origin serves Drive and
Studio. Each request carries `Authorization: Bearer`, refreshed a minute
before it runs out. When `/orgs` says `signed_in: false` the page shows
Sign in.

**Paths.** Studio's files are under `Studio/` in an org's Drive tree,
the layout Studio reads on a disk (`setlist-files`):
`Studio/Songs/<song>/<name>.song|.session|Media/…` and
`Studio/Setlists/…` (`.setlist`, `.event`, `People/<key>.person`,
`Teams/<id>.team`, `<name>.org`). On opening the page lists
`Studio/` a level at a time and reads every file under `Studio/Setlists/`
and every `.song`, in parallel; a song's `.session` when its setlist
opens. Signal's files (captures, cabinet IRs) are read from
`Studio/Signal/<path as the profile names it>` when its rig loads.

**Writes.** The page writes Studio's files as the desktop writes them
to a disk: a setlist edit through the setlist store, an arrangement or
mixer edit through the song's `.session` (`session-text`), saved soon
after each edit (`library::save_soon`). Each changed file is written over
the version the page read (its hash as listed): Drive's write is the
blob, then the file's hash set in the tree document. A write made over
another version is refused (`DriveError::Conflict`): the page reads that
file again and says so ("changed elsewhere first"); the edit is not
written over one it didn't see. Two writes that cross on the wire (each
checked against its own copy of the tree) both reach the node and Loro
keeps the later; the other page is then told the file changed and reads
it again. `library::watch` reads again every file another device changes
under `Studio/Setlists` and each song's folder, and the page shows it.
A share link writes nothing yet (Drive's "not built yet" 2).
**Comments** on a link's files (`comments`, `comment`) are in the
contract and Drive's client; no page shows them yet.

**Projects and links** are written as Drive's own documents, with no
route of Drive's own: the page opens the org's registry over `/sync`,
edits it with `drive-files`' functions (built for wasm with
`default-features = false`, the same rev as `drive-client`) and commits.
Signed in only: a page opened with a share link, or nobody signed in, is
refused (`DriveError::Denied`); an unknown project is `NotFound`.

**A share link** opens the setlist among its files (the first
`.setlist`). **Asked of Drive** (its "not built yet" 1): a link over
Drive-tree folders whose grant lists each file by its tree path
(`Studio/Setlists/…`, `Studio/Songs/…`), the setlist and what it
references; the page then reads them as it reads a signed-in org. Today
Drive's node skips a project's tree parts when it resolves a link
(`crates/drive-node/src/share.rs`, `resolve`: `if part.in_tree() {
continue; }`), so a link made for a project of tree parts opens with no
files until Drive serves them.

**`drive-client`** (Drive's `/sync` over Loro, a git dependency at
Drive's `main`) is wasm-only in `web-drive-access`. On wasm it needs
getrandom 0.3's backend cfg, `--cfg getrandom_backend="wasm_js"`, set in
`.cargo/config.toml`'s `[target.wasm32-unknown-unknown]` table only (as
Drive's own config does): native builds' flags, and kache's keys for
them, are unchanged.

### Keyflow's library (`apps/keyflow`)

Keyflow reads and writes the account's charts through the same `drive-access`
contract, as songs: **a chart is `Studio/Songs/<Title>/<Title>.session`**, the
chart inside it as the typed document, so Session opens the same file. `.kf` is
never the stored form. The rules are `keyflow-drive`'s (a library over the
contract, run by `drive-access-fake` in its tests); `drive-walk` lists the songs
(the walk Studio's page uses too) and `web-page` reads `config.json`.

| What | How |
|---|---|
| Home | `Studio/Songs` walked a level at a time; each song folder's `.session` is a row. None is read: a song is read when it is opened (Home says "Opening…", or why it couldn't) |
| Opening | the file read, its folder listed for the version (hash) it is at. A file that isn't text, or doesn't read as a song, is said and not opened, so it is never saved over |
| New chart | a song named `Untitled`, `Untitled 2`… (the library's names first); written with no base version, so a name made elsewhere meanwhile is never overwritten (it is kept as a copy, below) |
| Saving | about 0.8 s after the last change, one write at a time, over the version read (`DriveAccess::write`'s base). The status line: Saving…, Saved, or Not saved: the reason. Leaving with changes not kept asks the browser to warn |
| Changed elsewhere (`DriveError::Conflict`) | their file is read. The two changes are told from the version both began at; when doing them in either order leaves the same song (they touch different things), theirs is done to the page's copy of the Loro document, and both are written over their version ("Saved, with a change made elsewhere merged in"). When they overlap, or theirs doesn't read, nothing of theirs is written over: this page's version is kept as `<Title> (your changes)` (`… 2`), the page switches to it and says so. A song deleted elsewhere is written again, which overwrites nothing |
| Read-only | Drive's `Denied` on a write: "this song is read-only for you, so your changes stay in this page"; it isn't tried again |
| Not signed in | the made-up charts, labelled as examples, and a Sign in button (the `drive` client's PKCE sign-in, back to the callback `config.json` names). No `config.json`, or `?fixture`: the made-up charts and no network |

The site's `config.json` for Keyflow is `{ "drive": "/studio/api", "callback": "/auth/callback" }`
(`/` is the app on its own subdomain). Playback is its own worklet module (below).

### A chart shared by a link (`apps/keyflow`)

Info's Share makes a view or an edit link to the open chart: a Drive share of a
project whose one part is the song's `.session` file, so nothing beside it (no
recordings) goes with the link. The address is `/editor#share=<org>/<token>`; the
token is in the fragment, so no server logs it. Whoever opens it
(`keyflow_web_assembly::guest`) needs no account, and one signed in here is not
used. They come into the song's room as `link:<org>:<token>`; Drive says what the
link allows, and each of the chart's own devices holds them to it.

- A guest never writes the file. An edit link edits while one of the chart's own
  people has it open; a view link never does (`Live::barred`).
- Removed in Info, a link's guests are put out within seconds and it opens nothing.
- It needs a Drive that says `"meets": true` (in `/orgs`, and in a link's
  `/grant`). On an older one Info has no Share, and a link shows the
  chart as last saved and says so.
- A chart moved or renamed on Drive is another file: its links open nothing.
- **Check:** `PARTS=sharing tests/web/keyflow-drive.sh <public dir>`, and
  `cargo test -p keyflow-web-assembly guests_by_link -- --ignored` with
  `DRIVE_TEST_NODE`, a `drive-node` of the test's own.

### Keyflow's sound (`apps/keyflow`)

Keyflow's Play is the browser's one engine (`studio-web-engine`, the graph
Session runs), told the song with its chart's piano as one more track.

```
page (keyflow_web_assembly::playback::WebPiano, a `Playback`)
   │  Play pressed: AudioContext made and resumed there (UNLOCK), then
   ▼
/engine/keyflow-engine.js ── sound.json → the module and the piano, hashed, in /assets
   │  follow(json): the song whole once, then the edits that bring it to the next
   ▼
/engine/studio-engine.js ── decoder-worker.js: recordings, a piece at a time
   │
   ▼  (a MessagePort)
/engine/engine-processor.js (AudioWorklet) ── studio-web-engine.<hash>.wasm
```

- **What is told.** `playback::Telling` makes each `Told` from what the window
  hears: the song as it's played (`chart_playback::played_only`), its recordings
  named by their id on Drive, and the piano (`chart_playback::with_piano`),
  whose level and mute are its own track's. What changed since is told as the
  project's own edits (`session_text::changes`), so the notes sounding carry on.
- **Build.** `web/engine/build.sh` makes `dist/studio-web-engine.wasm` (11.8 MB,
  3.7 MB gzipped) and `dist/media-decoder.wasm`. `just keyflow-engine-into <dir>
  [<hashed dir>]` puts them, the scripts and the piano beside an app; `just
  web-app-keyflow` runs it with the module and the piano in the bundle's
  `assets/`: the server marks those immutable and everything of `/engine`
  `no-store`.
- **The piano** is Salamander Grand, CC-BY 3.0 (`THIRD_PARTY.md`), a
  `.signalpack` from `$KEYFLOW_PIANO` or the content folder, copied under its
  hash, never committed. It stays compressed in the worklet (14 MB): decoded
  whole it was 300 MB, enough for a phone to close the page. The samples the
  chart's notes play are decoded before they are played, the one a press
  strikes as it's struck, and the keys often played (C2 to C6) follow a little
  with each block; all held as 16-bit, at most about 60 MB. The page holds a
  press of Play until the chart is in and the clock steady.
- **Recordings** are read by signed URL, by range, in a worker, and never held
  whole: a WAV where its samples are, MP3, M4A, FLAC and Ogg Vorbis by
  `media-decoder.wasm` (`media-pieces`, `web/engine/decoder-module`), fetched
  for the first such file. A server that takes no ranges sends the file once,
  kept as it came.
- **Check:** `tests/web/keyflow-check.mjs` (playback at a phone's and a desktop's
  size on the examples; with a Drive node, a song with an mp3 beside it, heard at
  its own level, and a song whose recording is missing). Native:
  `cargo test -p keyflow-web-assembly pitches` (needs the pack: `KEYFLOW_PIANO`
  or the content folder; skipped without), and `studio-web-engine`'s own against
  the desktop's engine.

**What every implementation promises** is `drive-access-conformance`: a
folder lists its files and folders with their sizes; a file reads back
as listed; a range is exactly those bytes; a missing file or org is
refused; a change under a subscribed folder is told until the
subscription is dropped; a share link opens its own files and an unknown
one is refused; a project made is listed with its parts and documents, a
link made for it opens its parts' files at its level and for its person
and is listed until removed, and an unknown project is refused.
`drive-access-fake` passes it. Drive's node could run it
against itself through `web-drive-access` natively once that has a
native `fetch`.

### Players: where the set is (`show-position`)

Chart lights the bar playing and follows it. Lyrics lights the line
sung. The progress bar shows where the song is. The transport (Play and
Pause, the round Guide button, the section steps) moves it. All of them
go through one `ShowPlayer` (the `show-position` contract):

```rust
pub trait ShowPlayer {
    fn act(&self, action: &ShowAction) -> Result<(), ShowError>;
    fn position(&self) -> ShowPosition;
}
```

`ShowPosition` is the song (`{setlist id, song index}`), seconds into it,
playing or not, the rate, the guide, and when that was true (`stamp`, ms
on the page's clock). The page asks every animation frame and draws
`position.at(now)`, so it must be cheap. `ShowAction`s are `play_from`,
`cue`, `play`, `pause`, `seek`, `guide` and `ended` (roll-on to the next
song); `ShowPosition::apply` is their rule.

| Player | Its position from | Status |
|---|---|---|
| `ClockPlayer` | the clock alone: a set read along with, no sound | in, the default |
| `EnginePlayer` (`src/engine.rs`) | the web audio engine's playhead (`StudioEngine.playhead()`), once open and the song's session loaded | in: Synced, Follow, Full (the switch, or `?mode=`) |
| `RemotePlayer` | another device holding Tracks, over its show link | in: positions in, actions out (Control with `?follow=`) |

**The engine, mounted** (`EnginePlayer`): only in a mode that hears.
The first press that plays imports `/studio/engine/studio-engine.js`,
makes an `AudioContext` (from the press, so the browser lets it start)
and `StudioEngine.open` with `DriveMedia({api: config.drive, space: org})`
(the made-up library: `HttpRangeMedia('/studio/engine/media/')`). Each
song's session (`ProjectState`, as the page read it) is `load`ed as the
set reaches it, then sought and played; Pause is `stop`, the guide the
click (`set_metronome`). `position()` is the engine's playhead for the
song it holds, else the `ClockPlayer` it keeps for the song and the
guide. With `?follow=` the engine follows that show link
(`engine.follow(url)`). In an app that hears only references (Ignition,
FastTrackStudio) the `ClockPlayer` is the set throughout, and the reference is
kept where it is (`web::bring`). A song with no reference is heard as its
session says, as on a computer. The views' project edits go to the engine's copy
too (`engine.act`). The page's root says `data-engine="open"` (or
`failed: …`, `closed`).

**The mode switch** (`launcher_view::ModeSwitch`, over launcher-model's
`DeviceMode`; shared with the phone and the desktop): Control · Synced ·
Follow · Full in the Session tabs' top-right corner; a tap on the mode
shown opens its settings (Follow's Remote Ableton, Full's Detached, the
references). `src/players.rs` makes each mode's player and carries the
set over (song, place, guide, playing on); the engine of a mode left is
stopped and its context closed. The page's root says `data-mode`.
`?mode=` picks the first mode.

**Following another device** (`?follow=wss://…`): the device publishes
its `ShowPosition` as JSON at every change and once a second while
playing; a follower sends `ShowAction`s as JSON
(`{"do": "seek", "seconds": 42.0}`). M1 takes a position as of its
arrival; `transport-sync`'s clock estimate closes the gap when the
browser plays audio too (M2). The route
(`WS /studio/api/orgs/{org}/show/{setlist}`, relayed from the device) is
the session work's (`docs/devices-and-modes.md`).

### The Session tabs: the arrangement and the mixer

Session (and Editor, FX) show the arrangement, Mixer the mixer:
view-shell's `Shell` with a `Host` (`src/session_view.rs`) whose
`Source` is the song shown's session as the page read it. Edits apply
with the project's own rules in memory (and on the engine's copy when
one plays); the views' transport moves the page's player (Play, Stop,
Seek), so the arrangement's playhead is where Chart and Lyrics are.
Not yet: saving edits back to Drive (session documents), waveforms
(`Host::with_peaks` from Drive's `/sidecar/{key}/waveform`).

### A song on another of the person's computers

The same pages over a song that one of their computers plays
(`docs/devices-and-modes.md`, section 11, "The same in a browser"). The page
holds a copy of that computer's session and shows it through the same `Source`;
its iroh endpoint calls over the relay (a WebSocket), and the sound's packets go
from the page to a module of its own in an AudioWorklet
(`engine/far-sound-module.wasm`, `far-sound.js`), which decodes them there. The
endpoint runs on the page's main thread, so a frame that takes long makes the
sound's buffer longer; a Worker of its own would end that.

Measured 2026-12-28 against a computer with no sound device, always through the
public relay (`Unbreakable`: 161 tracks; opening includes that computer loading
it):

| | Opens in | Longest pause of the page | The page's memory |
|---|---|---|---|
| Chrome, 402 x 874 with touch | 15.7 s (10.4 s when loaded again) | 2.9 s | 412 MB |
| Chrome on a second computer, 1600 x 1000 | 12.5 s | 4.7 s | 568 MB |
| WebKit 26.4, 402 x 874, already open there | 8 s | 3.7 s | not told by WebKit |

Four seconds of it were compared sample for sample with that computer's own
render, its effects off: 384,000 of 384,000 the same (24 bit).

### Signal's tab, mounted

Signal, Switches, Macros and Browser show `signal-live-view`'s pages as
desktop Studio's Home does: the starter profile (the worship guitar)
unplugged, a controller, with **Load rig** in the sidebar. Load imports
`/studio/signal/signal_rig.js`, makes the rig (`SignalRig.create`, its own
context until the audio engine hands one over), takes the audio
interface (`useInput('mic')`) and loads the profile, each capture read
from Drive; the pages then play a `LinkedRig` (`Live::held`), its calls
posted to the node about 30 times a second, the rig's state asked 3
times a second and its frames (the tuner's) 10. Unload stops it. In a
mode that hears, Load opens the engine (if it isn't) and makes the rig
in the engine's context, mounted with `engine.mountSignal(rig, 2)`; a
track of the page's own ("Signal", input channel 2, armed, monitoring
on) is added to each session the engine loads, so the rig is heard
through its fader, sends and routing (`data-signal-mounted` on the
page's root). In Control the rig plays in its own context, as before,
and in Signal's own app always does: a song loading beside it can't hold it up.
Not yet: the profile from the session (a `ProfileDocument` over Drive)
and saving (`RigFiles` over Drive).

### Ignition's stage, its engine, Luau

The Lights tab draws the venue in 3D under Ignition's pages: **its own
page** (`apps/studio-web/stage-page`, bundled by dx into `stage/` beside the app,
`just web-stage`) in a frame the lazy `IgnitionStage` component
(`apps/studio-web/src/lights.rs`) makes. The shell downloads none of it
until a Lights tab opens.

**Why a page of its own.** Bevy forces wgpu's
`fragile-send-sync-non-atomic-wasm` on wasm, and anyrender_vello (Frame:
the arrangement and the mixer) doesn't build with it (its
`WasmNotSendSync` ignores the feature). One wasm can't hold both, so the
stage is a second wasm, not a wasm-split chunk of the first. (Check them
one package at a time: `cargo check -p studio-web -p stage-page
--target wasm32-unknown-unknown` unifies their features and fails.)

**What it reads** (`stage-web`'s `files`): with `?org=` and a Drive,
`Studio/Lighting/` in that org's tree, laid out as lighting-data's `data/`
(`venues/<venue>/…`, `profiles/<p>.ig-profile`, `gdtf/…`, the recording);
the room's model from `/tree/file?space=ORG&path=Studio/Lighting/venues/<venue>/model`.
Without, the made-up library's copy beside the page (`stage/data/`, Room
138, its profiles and recording). GDTF archives are held in memory
(`GdtfLibrary::from_archives`); with none, each fixture draws its
category's mesh. The stage's own meshes are `stage/meshes/`.

**What lights it** (`stage-web`'s `feed`), first that applies:

1. Ignition's engine in the page (below), once the holding page presses
   something or sends the song's show; or DMX frames the holding page posts: an `ArrayBuffer` of
   `[u16 LE universe][512 levels]`, repeated, held 2 s;
2. a remote Studio's frames over a WebSocket (`?lights=wss://…`, the same
   wire), held 2 s;
3. the song's show: the recording, at the song's seconds (the holding page
   posts `{song: seconds}`, `null` when nothing plays); M1's stand-in for
   the song's cooked show.

The host element says what it's doing: `data-stage` (`starting`, `drawn`,
`failed: …`), `data-pictures`, `data-lit` (channels up), `data-fed`
(`engine`, `remote`, `show`, `dark`), `data-ignition`.

**Ignition's engine** (`ignition-engine`, run by `stage-web`'s
`ignition`): the venue the stage read (`Rig::read` through a reader: the
same files, no folder), the shipped effect library laid over it
(`effect_library_folder::show::lay`, the desktop's), a desk made from the
rig (`desk_items::starting_desk_needing`), what's pressed on it
(`playback::Live::apply`) and the busk (`launcher_model::busk`), evaluated
by `show_cook::live_items` at 40 Hz on the page's clock. The holding page
posts `{busk: <BuskPress>}` or `{press: <PlaybackAction>}` (JSON values);
opening puts up the walk-in as the desktop does. The busk's drives are
done as `apps/studio`'s `lights_busk` does them for what reaches the desk:
holds, looks, release, hits, fills, builds, speed, the Macros page's
presses, the masters. Not yet: colour presets, lead points, the talking
light, freeze, song cues, the library looks' energy shaping, the pages
themselves wired to post (they run on the desktop engine's actions today).

**A song's show.** A song's session names its show on its `light-show` line
(`<song>/Ignition/<name>.ignition`, session text). The Lights tab reads the
session and that file from Drive and posts `{show: {song, show}}` once the
stage's page says it listens (`{stage: "ready"}`: a post before that is
lost); `{show: null}` lets it go. The engine joins the two texts
(`session_text::light_show::join`), lays the venue's palettes over the show's
and builds the lighting items against the venue's rig (`Ignition::play_song`),
then evaluates them at the song's seconds (`{song: seconds}`, held while
nothing plays): play, pause and seeks follow the transport. The host element
says `data-show` (`playing · N items · built in M ms`, or `failed: …`) and
`data-song`. DMX output is not touched. Not yet: per-frame effects that hear
the song's hits and levels (`Stage::music`), the venue's role fallbacks, the
show's own safety beyond the project's.

**Luau in the browser** (`luau-web`): mlua's Luau built for
`wasm32-unknown-unknown` with C++ exceptions as wasm exception handling
(every browser since 2022): libc++abi's runtime (LLVM 18, vendored, one
cast: `luau-web/cxx/FTS-PATCH.md`) and a wasm unwinder built by its build
script, libc++ 18 and wasi-libc from the dev shell (`devenv.nix`:
`CXX`/`CXXFLAGS`/`CXXSTDLIB_wasm32_unknown_unknown`, `LUAU_WEB_LIBCXX`,
`LUAU_WEB_LIBC`), WASI's calls answered in Rust (the module imports
nothing), C++'s constructors run once by `luau_web::ready()` (an
`_initialize` export makes lld build a reactor rather than wrap every
export). `light-effect-library` takes `web-time`'s clock on wasm. A
script's errors, `pcall` and errors raised from Rust behave as natively.

**WebGPU only.** Bevy's `webgpu` feature overrides `webgl2`; a WebGL2
fallback is a second build of the stage page, not done. Chrome, Edge and
Safari 26 have WebGPU; Firefox on Windows. Without it the tab says so
(`data-stage="failed: …"`).

**Sizes** (2026-12-09, `just bundle-web`): none of it is in the page's
wasm (33.5 MB, 10.2 MB brotli, as before); a Lights tab fetches

| File | Raw | Brotli | Gzip -9 |
|---|---|---|---|
| `stage/`'s wasm (Bevy, stage-3d, Ignition's engine, Luau, Studio's fixture types) | 50.8 MB | 8.8 MB | 13.7 MB |
| its JS glue | 184 KB | 26 KB | |
| `stage/meshes/` (the stage's own) | 3.4 MB | | |
| `stage/data/` (the made-up library's Room 138, GDTF, profile, recording) | 11 MB | | |

The engine and Luau add 1.0 MB brotli to the stage alone (7.8 MB); the
wasm is 40.7 MB of code and 9.2 MB of data.

**In the headless check** Chrome needs `--enable-unsafe-webgpu
--use-angle=swiftshader --enable-features=Vulkan --use-vulkan=swiftshader
--enable-unsafe-swiftshader`: without SwiftShader's Vulkan, Dawn loses the
device after a picture or two ("A valid external Instance reference no
longer exists") and Bevy stops. SwiftShader draws about a picture a
second at the browser's budget (`Screen::Browser`: the phone's dials at
0.75 scale, 30 fps).

### Checked in a browser (`tests/web/check.mjs`)

Headless Chrome over the DevTools protocol, no npm: the bundle served
under `/studio/` by Node's own server, at a phone's width (390) and a
desktop's (1440): Home lists the set; Overview its songs; Teams its
people; Chart engraves its pages on screen with its transport; Play
lights the bar; Lyrics follows the song as it plays, the Guide round
button toggles, section-forward seeks, Pause holds the place; a share
link opens its set; Ignition's tab renders, its stage draws and goes on
drawing, lit by the song's show, by frames the holding page posts and by
Ignition's engine in the page after a busk press; Signal's tab shows the
profile, Load starts the rig (a made-up microphone) and Unload stops it;
Session and Mixer paint the desktop's views into canvases; with
`?mode=full`, Play opens the web audio engine and Lyrics follows its
clock (Control fetches no engine); the Session page's mode switch starts
on Control, Full takes when pressed and its settings sheet opens; in
Full, Signal's Load mounts the rig on input 2 of an opened engine; Home
and Chart fetch no split chunk, and Ignition, Session and Signal each
fetch theirs on first open (`data-chunk-<name>`);
and with a stub Drive where nobody is signed in, Sign in goes to the
issuer with an S256 challenge, back to `/studio/auth/callback`.
Screenshots of each go to a folder it names.

`tests/web/drive-fixture.sh` runs the same check against a real Drive
node: it starts `drive-node` on a spare port (18196 by default) in a
temporary folder, puts the made-up library into its tree, serves the
page with `/studio/api` proxied to it (HTTP and `/sync`'s WebSocket),
opens the library from it, then puts a new setlist from outside and
checks that the page shows it without a reload.

### Not built yet

- Ignition's: see "Ignition's stage, its engine, Luau" above.
- The session's profile for Signal; a page for comments; guest writes
  through `edit` links (Drive's).

## Signal

Signal on the web is Signal's screen (`signal-live-view`) over a rig that
plays one of two ways, chosen in the sidebar under the profile:

1. **Practice · this browser**: the profile's patches run in the page's
   AudioWorklet, the same DSP as the desktop engine. The input (a device
   and a channel of it) and the output are picked there, and the latency
   is shown, measured with a loopback, with a plain verdict ("too late to
   play live: practice only").
2. **Live · Signal app**: the rig runs natively, in Signal on a computer
   with the interface (a Remote device), at native latency. The page is its
   controls, over a WebSocket to that computer (below, "Live mode"). This
   is the way to play live from any browser, Safari included.

**signal.fasttrackstudio.app opens straight into the rig** (the owner,
2026-12-15): the whole screen (`SignalLive`: top bar, the profile, the
chain, the switches), the factory Worship rig loaded, no sign-in. Setlists
live on fasttrackstudio.app. `/`, `/home` and `/rig` open the rig
(`Opening::wants_rig_first`); a set, a tab, a share link or `/demo` opens
the Launcher as before. The factory profile is served beside the rig
(`signal/factory/`, `scripts/factory-into.sh` in `just signal-into`). The
captures it names come with the desktop app alone: the web bundle has none
(`scripts/web-no-captures.sh` fails one that does), the page asks nobody for
them, and their blocks say "Not available on the web" and pass the sound
through (on a phone, the loaded rig's panel says it once). Any other path is read from Drive (`Studio/Signal/<path>`) when
signed in; a block whose file isn't there says "File missing". Both have
Choose file… for one of the player's own, kept in that browser and read
first.

| Piece | Where |
|---|---|
| The rig in wasm: the registry's browser half, the patches run a block at a time, the module's exports | `apps/signal/web-assembly` (assembly; `cdylib`) |
| The worklet processor, the module wrapper, the page side | `apps/signal/web-assembly/js/` |
| The controller: `LiveRig` over messages (`Command`), state mirrored | `features/signal/performance/signal-rig-link` |
| The pages, building for wasm (the routing grid in the DOM there, the tuner without a thread); the sidebar's Practice/Live panel (`tablet/audio.rs`) | `features/signal/performance/signal-live-view` |
| Live mode's link: a page's carrier, the gateway into a relay | `features/session/carriers/web-carrier` |
| The page: the rig started either way, the factory profile, rig-first | `apps/studio-web/src/signal.rs` |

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
  `{ numberOfInputs: 1, numberOfOutputs: 1, outputChannelCount: [2], channelCount: 1, channelCountMode: 'explicit', channelInterpretation: 'discrete', processorOptions: { wasm: <WebAssembly.Module> } }`.
  The page compiles the module once (`WebAssembly.compile`) and hands it
  over: no synchronous 7 MB compile on the audio thread.
- **Audio**: input 0 is the instrument: the whole stream comes in
  (`channelCount` set to the stream's, up to 32, `discrete`), and the
  processor plays the channel the page picked (`{ input: { channel } }`),
  so a channel past the first two needs no `ChannelSplitterNode` between
  the source and the worklet; output 0 is the rig, stereo. 128 frames a call,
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
  - `{ input: { channel } }`: the instrument's channel (0-based); one the
    stream lacks plays the first.
  - `{ quiet: bool }`: the rig's output silenced (the round-trip measure:
    a loopback mustn't feed the rig back into itself).
- **`'signal-probe'`**, the round-trip measure's processor (same file):
  plays a 2 ms burst of windowed noise and records the input from that
  very frame; the page cross-correlates (`findDelay`) and takes the
  median of the clicks heard.
- **No SharedArrayBuffer needed**: control and audio share one wasm
  instance in the worklet's thread. Cross-origin isolation is not required
  for Signal (it is for the engine's streaming).

### Mounting Signal's pages (for `apps/studio-web`)

On the page (Dioxus on the main thread), when Signal's tab is opened:

1. On Load (practice), `SignalRig.create({ base, context })`
   (`js/signal_rig.js`): with no context given, it opens the remembered
   input first and makes its own context at that device's rate, with
   `latencyHint: 0` (the smallest buffer the browser has; `'interactive'`
   where a number isn't taken) and the remembered output (`sinkId`);
   then it compiles the module, adds the worklet and makes the node.
2. `rig.useInput()` (the remembered choice; or `{ deviceId, channel }`):
   getUserMedia with `deviceId: { exact }`, `channelCount: { ideal: 32 }`,
   `echoCancellation`, `noiseSuppression` and `autoGainControl` false
   (and Chrome's `goog…` names), `latency: { ideal: 0 }`; on iPadOS and
   iOS, `navigator.audioSession.type = 'play-and-record'` first. Then
   `rig.load(profile, fetchBytes)`, where `fetchBytes(path)` fetches each
   capture or IR the profile names (the site's factory files, else Drive).
   The choices are remembered in `localStorage` (`signal.audio`), the
   device by id and by label (Safari gives a device a new id each load).
   `rig.useOutput(id)` (where `AudioContext.setSinkId` exists: Chrome,
   Edge), `rig.measure()` (the round trip), `rig.latency()` (all of it,
   for the panel), `SignalRig.devices()`.
3. Rust side: `signal_rig_link::LinkedRig::new(&profile.rig_patches(), rate,
   Arc::new(signal_rig_link::builtin_parameters))` is the `LiveRig` handed
   to `signal_live_view::Live::new`; a ~30 Hz task posts
   `linked.take_outgoing()` to the node (`{ command }` each) and feeds the
   replies back (`heard_state` for `"state"`, `heard_frames` for
   `"heard"`). The main thread never links the DSP: only
   `signal-rig-link` and the effect contracts.
4. As a controller of another machine's rig (live mode), the same
   `LinkedRig`, from `signal_rig_link::RigDial` over `web-carrier`
   (below).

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

The factory Worship rig (22 patches, its 12 captures and IRs) in
headless Chromium's worklet on the same machine: 28% of a quantum, no
glitches after the first quantum.

### Latency, measured (2026-12-15)

The rig adds none of its own (it runs inside the 128-frame quantum). What
the player hears late by is the browser's input and output paths. No
browser reports the input half (`baseLatency + outputLatency` is the
output's only), so the number that counts is a **measured round trip**:
`rig.measure()` (the sidebar's "Measure round trip"; `js/demo.html?auto…`
and `js/test/latency-check.mjs` from a script) plays a 2 ms burst out and
finds it on the input, 10 clicks a run, 3 runs, median shown.

**How these were measured.** No cable was patched (the owner was playing
on the Galaxy 32, and its routing matrix isn't reachable from Linux), so
each loop is digital: on battleship a temporary PipeWire null sink
(`Signal latency loop`), the browser playing into it and recording its
monitor (`PULSE_SINK`/`PULSE_SOURCE` for that browser only; nothing else
in the graph touched); on voyager Pro Tools Audio Bridge 2-A (its output
is its input). So the figures are **the browser's and the OS's part**; an
interface adds its own buffers and converters on top, the same for every
row (the Galaxy 32 at quantum 128: one quantum out, one quantum plus 32
frames in, about 6 ms, plus its converters). With a cable, the sidebar's
Measure gives the whole figure; add it here when it's taken.

| Where | Browser | Settings | Round trip (mean, SD, n) | Reported out | Glitches |
|---|---|---|---|---|---|
| Linux (PipeWire 48 kHz, quantum 128) | Chromium 158 | defaults (`latencyHint: 0`) | **55.4 ms**, 0.2, 30 | 2.7 + 28 ms | 0 |
| | Chromium 158 | `--audio-buffer-size=512` | 44.7 ms, 0.2, 30 | 2.7 + 30 ms | 0 |
| | Chromium 158 | `--audio-buffer-size=256` | 23.4 ms, 0.2, 30 | 2.7 + 15 ms | 0 |
| | Chromium 158 | **`--audio-buffer-size=128`** | **18.1 ms**, 0.2, 30 | 2.7 + 7 ms | 0 |
| | Chromium 158 | 128 + `PULSE_LATENCY_MSEC=3` | 17.9 ms, 0.6, 30 | 2.7 + 4 ms | 2 |
| | Firefox 161 | defaults | 226 ms, 30, 30 (69–242) | 25 ms | 0 |
| | Firefox 161 | `media.cubeb_latency_mtg_frames` (and `_msg_`) 128 | **49.8 ms**, 4.8, 29 | 4.7 ms | 0 |
| | Firefox 161 | the same + `PULSE_LATENCY_MSEC=5` | 49.9 ms, 0.2, 29 | 3.8 ms | 0 |
| | native (PipeWire's JACK, `jack_iodelay`) | quantum 128 / 64 | **2.7 ms** / 1.3 ms | | |
| macOS 26 (voyager, M-series) | Brave (Chromium) | defaults (`latencyHint: 0`), `setSinkId` | **7.4 ms**, 0.2, 30 | 2.7 + 5 ms | 0 |
| | Safari, Firefox, Chrome | | not run: a browser without a microphone grant can't capture over ssh (macOS asks a person); Safari's 100 ms is the research's (below) | | |

"Glitches" counts quanta the worklet saw skipped after its first (every
run counts one at start). Native Signal runs at the graph's quantum and
adds nothing, so its round trip is the `jack_iodelay` row plus the
interface. Estimated whole round trips on the Galaxy (loop + about 7 ms):
native about 10 ms; Chromium with `--audio-buffer-size=128` about 25 ms;
Chromium's defaults about 62 ms; Firefox tuned about 57 ms.

Published figures for what wasn't run here
(`/run/media/Development/research/web-low-latency-audio-2026-12.md`):
Firefox on macOS about 14 ms (REAPER 11 ms on the same machine), Chrome
on macOS 19–52 ms, **Safari on macOS about 100 ms** (it ignores
`latencyHint`; about 75 ms of it is input buffering), Windows 60–105 ms
in every browser, iPadOS Safari unmeasured and unreliable with USB
interfaces.

**What to use when:**

- **On stage, or whenever it must feel like an amp: Live mode.** The
  sound is made natively (Signal as a Remote device) at the interface's
  own latency, and any browser, Safari and iPad included, is its controls.
  The control link adds nothing to the sound (a page's press reaches the
  rig in a few ms over the network).
- **Practice in a browser:** Chrome or Edge on a Mac (about 7 ms plus the
  interface: playable), then Firefox on a Mac (published 14 ms). On Linux,
  Chromium with `--audio-buffer-size=128` (18 ms plus the interface:
  playable, a little late); its defaults (55 ms) and Firefox (50 ms tuned,
  226 ms by default) are practice only. Windows and Safari: practice only.
- **iPad**: a native app (or an AUv3) running the same Rust engine; a
  page can't reach native audio on iOS. Not built.

The sidebar says this to the player: the measured figure in green (12 ms
or less: playable live), amber (20 ms or less) or orange (more: "practice
only… for the stage, use Live"), and a line for Safari, Windows and
Chrome on Linux from the browser's own name.

**Linux settings.** For Chromium, `--audio-buffer-size=128` is the one
setting that counts (Chrome otherwise keeps 512 frames of output on
PulseAudio); `PULSE_LATENCY_MSEC` adds nothing and brings glitches at 3.
For Firefox, `media.cubeb_latency_mtg_frames` (and the older
`media.cubeb_latency_msg_frames`) at 128 in `about:config`. PipeWire's
`PIPEWIRE_LATENCY` doesn't reach a pipewire-pulse client. The graph's
quantum (128 on battleship) is the floor; at 64 the native loop halves
(1.3 ms), the browsers keep their own buffers.

### Multichannel inputs (a channel of a 32/64-channel interface)

Measured on battleship with the Galaxy 32 (64 in, 64 out) and patchbay's
40-channel "Studio Inputs":

| Browser | Channels getUserMedia gives | Channel 25 (Guitar 1 DI, Galaxy AUX24) |
|---|---|---|
| Firefox 161 | up to 32 (`getCapabilities().channelCount.max` 32) | **yes**: pick Input 25 in the sidebar |
| Chromium 158 | 2, whatever is asked | no: the panel says so and plays channel 1 |

For Chrome, a source of its own with the guitar on its first channel is
the way: patchbay offering a 1-channel "Guitar DI" (not added: waiting
on the owner's go). Safari captures mono only (the research).

### Live mode: the browser as controls of a native rig

```text
 page: RigDial ⇄ WebCarrier ⇄ Socket ══wss══▶ TLS front ──▶ Gateway (127.0.0.1:47713)
                                                              │ joins the relay with the page's pass
 Signal (Remote device): RigServer ◀── lan-carrier's relay (:47712) ◀──┘
```

- **Native side**: Signal as a Remote device (`signal --remote-device`, or
  `--follow-session <host>`) serves its rig on the rig link (port 47712, behind its pass,
  `rig-link.pass` in Signal's home) and now also runs a **gateway** for
  web pages on `127.0.0.1:47713` (`signal_assembly::web_port`). A page
  brings the pass; the gateway joins the relay with it as the page's peer
  (the relay checks it, as for a phone) and carries frames both ways
  (`web-carrier`'s `wire`: binary WebSocket messages, a ping for the
  control round trip). A Load from a page with no profile of its own
  plays the device's library profile (`Asked::Load(null)`).
- **Page side**: Live · Signal app in the sidebar: the gateway's address
  and the pass (remembered in this browser), Connect. The page mirrors the
  rig the machine plays (its profile, its patches) and shows the control
  link's round trip. `apps/signal/desktop-assembly/src/tests/web_live.rs`:
  a page loads the device's rig and plays a patch on it, a wrong pass is
  refused. `cargo run -p signal-assembly --example web_live_device` runs
  a Remote device with no sound card for trying it.
- **`wss://` with a trusted certificate.** A page on https may open only
  `wss://` to another host, and Safari blocks even `ws://localhost`. The
  gateway speaks plain `ws://` on 127.0.0.1; the trusted front is the
  computer's tailnet name, whose certificate Tailscale issues:

  ```sh
  tailscale serve --bg --https=47713 http://127.0.0.1:47713   # on the Signal computer
  # the page: wss://<computer>.<tailnet>.ts.net:47713, the rig link's pass
  tailscale serve --https=47713 off                           # to stop
  ```

  Any device on the tailnet (a Mac, an iPad, a phone) reaches it; nothing
  is open beyond the tailnet. On battleship this has **not been switched
  on yet** (waiting on the owner's go). A browser on the Signal computer
  itself can use `ws://127.0.0.1:47713` from Chrome or Firefox without it.
  Without Tailscale, the LAN hub (`docs/mcp/devices.md`, #1182) is the
  other way to a trusted name; not built for this.

### Open: layout rule 8

`apps/signal/web-assembly` is a second assembly over the effect engines
(`reverb-engine`, `nam-engine`, …): editing one of them now recompiles four
crates (engine, studio, studio-engine, signal-web), one over
`impl-recompile-limit` (3). Any browser build of the engines will do this.
The owner decides: raise the limit, count wasm-only assemblies apart, or
move the registry into a shared crate both assemblies use.

### Blocks that run in the browser

Every built-in a rig's blocks use, made as `studio-engine`'s registry makes
them (`apps/signal/web-assembly/src/effects.rs` ports it).
`apps/studio/engine-assembly/src/tests/web_fixtures.rs` renders each through the
desktop engine's own rig, and `apps/signal/web-assembly/scripts/test.sh` holds the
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
  settings' `latency` at best echoes what was asked; Chrome always says
  21 ms). Output latency is `ctx.baseLatency + ctx.outputLatency`
  (Chrome reports both; Safari has `outputLatency` since 18.4; Firefox
  reports `outputLatency`, `baseLatency` 0). Hence the measured round trip.
- **Output device**: `AudioContext.setSinkId` in Chrome and Edge only;
  Firefox and Safari play on the system's output (the panel says so).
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
- **Run in Chromium and Firefox on Linux, Brave (Chromium) on macOS.**
  Safari: not run (no microphone grant over ssh); its numbers are the
  research's.
