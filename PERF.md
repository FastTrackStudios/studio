# Performance baselines

Every number has the command that produced it next to it, so it can be
measured again. Add a row when something starts working; never edit an old
row, add a new dated one instead. Without a before there's no later.

## Step 0: the skeleton (2026-11-30)

Measured on thebattleship (Ryzen 9 9950X3D, 32 threads), in the devenv shell
(Rust 1.99.1, mold, kache 2.4 as the rustc wrapper), at commit `rw/step0-workspace`,
**with the machine busy**: load average 23 to 38 from other builds the
whole time. 6 crates of ours, 382 crates in all.

### Building

| What | Time | Command |
|---|---|---|
| First build ever on this machine (git fetch of architect, downloads, ~190 crates not yet in kache, clippy) | 3 m 18 s | `cargo clippy --workspace --all-targets -- -D warnings` |
| Clean-ish check: an empty `target/`, every crate restored from kache | 0.83 s | `cargo clean && cargo check --workspace --all-targets` |
| Warm check, nothing changed | 0.06 s | `cargo check --workspace --all-targets` |

kache on the clean-ish check restored by reflink: `kache stats --last-build`
showed 180 MiB restored, 0 B copied.

### Testing

| What | Time | Command |
|---|---|---|
| Every test, first run after the check (builds the test targets) | 0.67 s | `just test` |
| Every test, warm | 0.27 s | `just test` |

24 tests: `time` 8, `xtask` 10, `telemetry` 2, `system-clock` 2,
`studio-engine` 1, `engine` 1 (runs the real binary).

### What an edit recompiles

The recorded budget (`layout-budget.txt`), printed widest first:

```text
$ cargo xtask layout --rebuilds
   3  contract  time
   2  impl      system-clock
   1  assembly  studio-engine
   1  library   telemetry
   0  app       engine
   0  tool      xtask
```

Measured: a new comment line in one file (a real change, so kache can't
restore it), then a build of the workspace. Each file was reverted and rebuilt
before the next.

| Edited | Recompiled | Time | Command |
|---|---|---|---|
| `system-clock` (an implementation) | system-clock, studio-engine, engine | 0.30 s | `echo "// probe $(date +%s%N)" >> features/engine/clock/system-clock/src/lib.rs && cargo build --workspace` |
| `studio-engine` (the assembly) | studio-engine, engine | 0.27 s | the same, on `apps/studio/engine-assembly/src/lib.rs` |
| `telemetry` (a library) | telemetry, engine | 0.97 s | the same, on `features/session/telemetry/telemetry/src/lib.rs` |
| `time` (a contract) | time, system-clock, studio-engine, engine | 0.76 s | the same, on `foundation/time/src/lib.rs` |

Each recompiled set is exactly the budget's count plus the edited crate.
`cargo xtask layout` fails if an implementation ever recompiles more than three.

### The engine starting

The engine reports its own start time as `histogram.engine_start_ms` (from
`main` to the engine built, telemetry set up included), exported to the
collector. It's printed on stderr too: `OTEL_SDK_DISABLED=true cargo run --bin engine`.
For the record, a debug build reported 0.88 ms exporting (the whole process
took 7 ms and exited 0) and 0.09 ms with `OTEL_SDK_DISABLED=true`
(`./target/debug/engine`). That's no baseline worth tuning against: one start
of a program that does nothing. Record a real one when step 1's engine opens a
sound card.

## Step 1: the engine plays a click (2026-11-30)

Measured on thebattleship (Ryzen 9 9950X3D, 32 threads), devenv shell (Rust
1.99.1, mold, kache), branch `rw/step1-engine`, **with the machine busy**:
load average 9 to 57 from other workers' builds. 20 crates of ours.

### The graph's own cost (the benchmark, moved from the spike)

`cargo bench -p studio-engine --bench overhead` (the `bench` profile: release).
Stereo chains of processors that only look up their two ports; the
overhead per processor per block is (graph − fixed chain) / processors.

| Frames | Processors | Through the graph (median) | Fixed chain by hand (median) | Per processor per block |
|---|---|---|---|---|
| 64 | 10 | 1.101 µs | 60.78 ns | 104 ns |
| 64 | 100 | 10.41 µs | 545.7 ns | 99 ns |
| 64 | 1,000 | 108.6 µs | 5.284 µs | 103 ns |
| 512 | 10 | 1.783 µs | 60.75 ns | 172 ns |
| 512 | 100 | 18.97 µs | 545.7 ns | 184 ns |
| 512 | 1,000 | 215.7 µs | 5.259 µs | 210 ns |
| | `clock_twice` (timing one processor) | 41.36 ns | | |

The spike measured 108 to 114 ns at 64 frames and 220 to 246 ns at 512; the
bound that keeps it true is `apps/studio/engine-assembly/src/tests/graph/overhead.rs`.

### The engine

Debug build (`cargo build -p engine`: the dev profile, opt-level 1), offline
output, 256-frame blocks, `OTEL_SDK_DISABLED=true`. The script starts the
engine on a free port, reads its start line, plays, renders, prints the
meters and stops it by its PID:
`OTEL_SDK_DISABLED=true NO_COLOR=1 RUST_LOG=info ./target/debug/engine serve --addr 127.0.0.1:0 --output offline --block 256`,
then `engine play`, `engine render --seconds 60 --out /tmp/render.wav` (three
times), `engine stats`, with `STUDIO_ENGINE` set to the address it printed.

| What | Number | Where it comes from |
|---|---|---|
| Engine start: `main` to listening (telemetry, graph, device, socket) | 0.74 to 0.85 ms (one start of five 1.96 ms) | `histogram.engine_start_ms` on the `engine started` line |
| Render speed, 60 s of the click graph to a WAV | 608 to 662× real time (91 to 99 ms for 60 s) | `engine render` prints it, from the server's `x-render-micros` |

Most of a render's time is interleaving and WAV encoding, not the graph:
the graph's own load (below) would allow thousands of times real time.

Per-processor load for the click graph, from `engine stats` after those
three renders (8,640,000 frames, 33,750 blocks of 256; the budget per block
is its own length, 5.33 ms):

| Meter | Load | Peak | 99% of blocks under | Longest | Over budget | Latency |
|---|---|---|---|---|---|---|
| graph (the whole block) | 0.016% | 0.37% | 4 µs | 19.7 µs | 0 | 0 |
| transport | 0.001% | 0.08% | 1 µs | 4.1 µs | 0 | 0 |
| metronome | 0.005% | 0.30% | 2 µs | 16.2 µs | 0 | 0 |
| outlet | 0.003% | 0.10% | 1 µs | 5.6 µs | 0 | 0 |
| wake-up lateness | 0% | 0% | 1 µs | 0 µs | 0 | 0 |

Wake-up lateness is 0 offline by definition (the offline device is never
late); the sound card measures it against its own frame count. No number
here is from the sound card: no automated run opens it.

### Testing

| What | Time | Command |
|---|---|---|
| Every test, warm (151 tests) | 0.96 to 2.24 s over eight runs | `just test` |

The longest single test binary is the app's (it starts the real engine
twice and drives it over HTTP and MCP): 0.01 s of test time.

### What an edit recompiles

```text
$ cargo xtask layout --rebuilds
  17  contract  time
  15  contract  processor
   6  contract  audio
   6  contract  transport
   4  contract  audio-device
   3  library   telemetry
   2  impl      graph-engine
   2  impl      metronome
   2  impl      offline-device
   2  impl      sound-card
   2  impl      system-clock
   2  impl      transport-engine
   1  assembly  studio-engine
   0  contract  dmx
   0  app       engine
   0  contract  midi
   0  library   transport-conformance
   0  fake      transport-fake
   0  contract  video
   0  tool      xtask
```

Every implementation recompiles itself, the assembly and the app (2), as
the layout wants. `time` and `processor` are the expensive ones, as the
plan expected: every contract and implementation stands on them.

## Step 2: a project plays (2026-11-30)

Measured on thebattleship (Ryzen 9 9950X3D, 32 threads), devenv shell (Rust
1.99.1, mold, kache), branch `rw/step2-project`, load average 9 to 13 from
other workers' builds. Debug build (the dev profile, opt-level 1), as step 1.

### Rendering a generated project

16 tracks at gain 0.25, each with 90 audio items of 2 s back to back (1,440
items, three minutes), fading in and out over 10 ms, reading four stereo
float WAVs; metronome off; 256-frame blocks; offline output, rendered with
`Engine::render_into` (no WAV encoding):
`cargo test -p studio-engine --lib perf:: -- --ignored --nocapture` (three runs).

| What | Number |
|---|---|
| Open: JSON read, 1,456 actions as one step into the document, 4 media decoded, 32 processors added and the graph committed | 217 to 223 ms |
| Render speed, 180 s | 2.117 to 2.122 s: **85× real time** |
| The whole block (graph), mean / 99% under / longest | 60 µs / 128 µs / 148 to 388 µs of a 5,333 µs budget (1.13% load) |
| One track's audio items player (90 items), mean / 99% under | 3.0 µs / 4 µs a block (0.057% load each) |
| One track fader, mean / 99% under | 0.3 µs / 1 µs a block (0.005% load each) |
| Blocks over budget, any meter | 0 |

The players scan every item of their track each block; the 16 of them are
48 µs of the 60. Sorting the schedule by start and keeping a cursor is the
first thing to do if that ever matters. The rest is per-connection copying
(plan weakness 10): 33 connections.

### Edit to audible

An edit to the document is heard from the **first block that starts after
`execute` returns**: on the offline output exactly that block (proved by
`apps/studio/engine-assembly/src/tests/project.rs`,
`an_edit_while_playing_lands_on_the_next_block_and_rendering_allocates_nothing`);
on a sound card, at most one block late (the block in progress finishes
first): 5.3 ms at 256 frames. The control side's work for one edit to a
16-track, 1,440-item project is the document diff and a re-follow of every
track; it isn't timed yet.

### Testing

| What | Time | Command |
|---|---|---|
| Step 2's crates and the engine (115 tests), warm | 4.6 s (three runs: 14.7, 4.6, 4.6) | `cargo test -p track -p track-conformance -p track-fader -p item -p audio-item -p audio-item-document -p audio-item-player -p media -p media-conformance -p media-store -p project -p project-conformance -p project-document -p studio-engine -p engine` |
| Of which: 100 copies, 600 edits, a fifth of messages lost | 3.2 s | `cargo test -p project-document --lib tests::collaboration` |
| Every test in the workspace, warm | 70 s | `just test` |

`just test` is now dominated by other ports' tests (`tests/stability.rs` 21 s,
`tests/edit_vault.rs` 18 s), not by step 2's.

### What an edit recompiles

```text
$ cargo xtask layout --rebuilds   (step 0 to 2's crates; the ports' are in layout-budget.txt)
  29  contract  time
  25  contract  processor
  11  contract  track
  10  contract  audio
   8  contract  item
   7  contract  media
   7  contract  transport
   5  contract  audio-device
   5  conformance processor-conformance
   5  library   telemetry
   4  contract  audio-item
   4  contract  project
   2  impl      audio-item-document, audio-item-player, graph-engine, media-store,
                metronome, offline-device, project-document, sound-card,
                system-clock, track-fader, transport-engine
   2  conformance audio-device-conformance, time-conformance, transport-conformance
   1  assembly  studio-engine
   1  conformance media-conformance, project-conformance, track-conformance
   0  app       engine
```

Every implementation still recompiles itself, the assembly and the app (2).
Counts rose with lean-0.1.1, which counts dev edges: a suite, or a crate
whose tests use a contract, is now a dependent.

## Step 3: the app (2026-11-30, rw/studio-app)

Thebattleship, dev profile. The window is drawn headless (a `VirtualDom`,
no display) in every test; frames are ticked by the test.

### Moving the pointer re-renders nothing but the pointer

```text
$ cargo test -p studio --lib rerenders:: -- --nocapture
over 120 pointer moves and frames:
  the mover's window [root 0, arrangement 0, mixer 0, transport 0, pointer 120, others 0]
  the other window   [root 0, arrangement 0, mixer 0, transport 0, pointer 0,  others 60]
one edit (add a track): [root 0, arrangement 1, mixer 1, transport 0, pointer 0, others 0]
```

The other window draws the mover's pointer at the presence rate (every
other frame, 30 a second). Before `others` held what's drawn rather than the
session's devices, a heartbeat (`heard_ms` changing) re-rendered it too: 1
extra render per two seconds per person.

### Two people and the engine over a lossy network

```text
$ cargo test -p studio --lib together::everyone -- --nocapture
convergence: 120 edits by 3 people, the engine following; 95 deliveries lost of the
157 frames sent (most to 3 others) before repair; 3 heartbeat rounds to agree;
194 frames sent in all
```

### Playing offline, through the window's transport action

```text
$ cargo test -p studio --lib app:: -- --nocapture
multitrack-click.RPP, 2 s:  graph: 375 blocks, load 0.1%, peak 1.2%, p99 8 us, 0 over budget
session folder, 1 s:         graph: 188 blocks, load 0.1%, peak 4.8%, p99 32 us, 0 over budget
```

### The window's own frames, headless, real time

```text
$ cargo run -p studio -- reference/6985ad98f/sessions/multitrack-click/multitrack-click.RPP --people 2 --offline --headless
You:   3 tracks, 3 items, 3 regions; 1 others here; 58 fps · frame 17.1 ms, 99% under 17.9, longest 17.9 · 0 long · 0 renders/s · 0 messages/s
Guest: 3 tracks, 3 items, 3 regions; 1 others here; 57 fps · frame 17.2 ms, 99% under 20.9, longest 20.9 · 0 long · 0 renders/s · 0 messages/s
```

### Testing

```text
$ time cargo test -p studio        (built)
21 tests; 8.4 s wall, of which the tests run 0.2 s
```

## The show engine: lighting cooked and played (2026-12-02, rw/show-engine)

(Superseded: the show is no longer cooked. See "Lighting evaluated live"
below; this and the next two sections are the cook's numbers, kept for
the comparison.)

Measured on airlock (Apple M4, 10 cores, macOS), in the devenv shell (Rust
1.99.1), the `dev` profile (optimised, with debug info), **with the machine
busy**: load average 9 to 11 from other builds. Each number is one run.

The show is **cooked** on the control side (every DMX frame played through
the cue engine, `light-show` and `light-playback`, and encoded by
`dmx-encode`, with each fixture's colour solved onto its emitters) and
**played** on the real-time side (`show-cook`'s `Player`: a frame's changes,
written as DMX events on the frame it starts on). So the cost is in two
places: cooking, once per edit, for the whole stretch of timeline; and a
few nanoseconds a block on the audio thread.

### By fixture count

RGBW pars (8 channels, so every frame solves four emitters per par), 64 to a
universe; a cue every beat for 10 s at 120 bpm, a different colour and level
on every par with a quarter-second fade, so every DMX frame changes every
par. 40 DMX frames a second; blocks of 256 frames at 48 kHz.

```text
$ cargo test -p show-engine --lib tests::cost -- --nocapture
| fixtures | universes | cook, per DMX frame | play, per 256-frame block | play, a block with a frame that changes | events in it |
|---|---|---|---|---|---|
| 8 | 1 | 27 µs | 84 ns | 0.4 µs | 24 |
| 32 | 1 | 106 µs | 88 ns | 1.1 µs | 97 |
| 128 | 2 | 433 µs | 118 ns | 3.7 µs | 389 |
| 512 | 8 | 1887 µs | 232 ns | 14.4 µs | 1557 |
```

Cooking is about 3.5 µs a fixture a frame: 10 s of a 512-fixture rig takes
0.75 s to cook, a four-minute song 18 s. Playing is under 15 µs for the
heaviest block (1,557 channels changing at once), against a block's budget
of 5,333 µs.

### A real show

Bye Bye Bye's shipped cue list at the Norco venue (69 fixtures on two
universes, the shipped profile's effects and looks), a cue a bar at 173 bpm:

```text
$ cargo test -p show-engine --lib tests::no_alloc -- --nocapture
Bye Bye Bye at Norco: cooked 30 s (1201 frames) in 1038 ms (865 µs a frame); played 5000 blocks of 256: 71 ns a block, 12927 events
```

The recipes (selections, tricks, phasers) cost far more to cook than direct
values: 865 µs a frame for 69 fixtures, against 433 µs for 128 pars of
plain values. A four-minute song at Norco cooks in about 8 s, so an edit
reaches the lights seconds later for a whole song; cooking only around the
playhead (or in the background, nearest first) is the next thing to do.

## Large cues on time: a DMX port holds a whole frame (2026-12-02, rw/show-engine-2)

`foundation/dmx` now sizes every DMX buffer and delay line for at least
`EVENTS_PER_BLOCK` = 2 × 8 universes × 512 channels = 8,192 events, whatever
the graph's `Format::events` (64 in the engine), so a cue that changes the
whole rig is sent in the frame of its downbeat instead of over later blocks.
The memory: a `DmxEvent` is 12 bytes, so 96 KiB per DMX port and per DMX
delay line, made with the graph (one port per lighting track's player, one
for the outlet). Same machine and conditions as the entry above.

```text
$ cargo test -p show-engine --lib -- --nocapture tests::cost tests::no_alloc
| fixtures | universes | cook, per DMX frame | play, per 256-frame block | play, a block with a frame that changes | events in it |
|---|---|---|---|---|---|
| 8 | 1 | 31 µs | 82 ns | 0.4 µs | 24 |
| 32 | 1 | 105 µs | 91 ns | 1.2 µs | 97 |
| 128 | 2 | 434 µs | 127 ns | 4.8 µs | 389 |
| 512 | 8 | 1877 µs | 246 ns | 15.9 µs | 1557 |
Bye Bye Bye at Norco: cooked 30 s (1201 frames) in 1021 ms (850 µs a frame); played 5000 blocks of 256: 74 ns a block, 12927 events
```

Unchanged within noise: the bigger buffer costs nothing per block (it's
cleared by length, not by capacity).

## An edit reaches the lights: the playhead's part cooked first (2026-12-02, rw/show-engine-2)

The cook now runs on a thread of its own per player, in chunks of 80 DMX
frames (2 s at 40 Hz): on an edit, the two chunks from the playhead are
cooked and handed over first, then the rest (forward, then from the start),
each version swapped in by the processor and the one it replaces given back
to be freed on the control side. Same machine and conditions as above.

```text
$ cargo test -p show-engine --lib tests::edit -- --nocapture
Bye Bye Bye at Norco, 4 min: first cook 7.0 s; an edit at 2:00 on the wire in 107 ms (published after 103 ms), recooked whole in 7.1 s; 50347915 blocks ran meanwhile, the longest 46 µs
```

An edit to the cue under the playhead at 2:00 is on the wire 107 ms after
it's made (before: the whole song first, about 8 s). Of that, most is
playing the cue list unencoded from the start up to the playhead (a cue
list's tracking needs it) and cooking the 160 frames there. The whole
four-minute show is recooked 7.1 s after the edit, behind it; the real-time
side ran 50 million blocks meanwhile (parked, as fast as the test could run
them), the longest 46 µs.

## Lighting evaluated live, on a lighting tick (2026-12-03, rw/show-engine-2)

Nothing is cooked ahead. The control side **builds** what plays
(`show_cook::live::Lights` for a cue list, `live_items::ItemLights` for a
track's lighting items: what time doesn't change, worked out once, and an
arena sized for a frame's working memory); the **lighting tick**
evaluates each DMX frame just before it's due by the audio clock,
allocating nothing; the processor places each frame's changes on the
sample it starts on.

```bash
devenv shell -- cargo test -q --release -p show-engine --lib tests::cost -- --nocapture --test-threads 1
```

Measured on airlock (M-series Mac mini), release, with other builds
running (load average about 7): a slower machine or a busier one is
slower, so no test asserts any of these.

| rig | fixtures | build (control side) | evaluate a frame: mean | worst | arena | `process`, block of 64: mean, worst | block of 256: mean, worst |
|---|---|---|---|---|---|---|---|
| Bye Bye Bye at Norco (shipped profile) | 69 | 131 ms | 452 µs | 625 µs | 4,223 KiB | 0.4 µs, 11 µs | 0.5 µs, 9 µs |
| RGBW pars, a cue a beat | 8 | 4 ms | 11 µs | 26 µs | 1,027 KiB | 0.2 µs, 2 µs | 0.3 µs, 16 µs |
| RGBW pars, a cue a beat | 69 | 30 ms | 105 µs | 128 µs | 1,055 KiB | 0.4 µs, 13 µs | 0.5 µs, 13 µs |
| RGBW pars, a cue a beat | 128 | 55 ms | 192 µs | 245 µs | 1,323 KiB | 0.4 µs, 10 µs | 0.5 µs, 7 µs |
| RGBW pars, a cue a beat | 512 | 236 ms | 872 µs | 1,000 µs | 5,043 KiB | 1.4 µs, 26 µs | 1.8 µs, 26 µs |

### Why a tick and not `process`

At 48 kHz a block of 64 frames has 1,333 µs and a block of 256 has
5,333 µs, for the whole graph. Evaluated inside `process`, the block
holding a DMX frame start would spend up to 625 µs (Norco, 47 % of a
64-frame block) or 1,000 µs (512 pars, 75 %) on the lights alone, before
any audio, once every 19 blocks: a deadline missed as soon as the audio
graph needs the rest. On the tick, `process` only copies bytes that are
already worked out: at most 26 µs a block at 512 fixtures, 11 µs at Norco
(the worst is a block with a whole frame's changes to send). The tick has
25 ms per frame at 40 Hz; its worst frame uses 4 % of that at 512
fixtures.

The tick is timed from the audio clock, not its own: every block the
processor says where the playhead is and on which engine sample; the tick
evaluates the frames that start in the next block and two DMX frames
beyond, each stamped with its timeline frame and due sample; the processor
writes each on that sample. A cue at bar 3 lands in exactly the frame
holding bar 3's sample, through a tempo change, in blocks of 64, 256 and
1,024, with the tick inline and stepped between blocks
(`show-engine/tests/downbeat.rs`). Offline renders run the tick inside the
processor before each block reads (`ShowEngine::offline`,
`LightingSource::offline`): the same frames every render.

### What the control side rebuilds per change (Norco)

```bash
devenv shell -- cargo test -q --release -p show-engine --lib tests::cost::what_each_change -- --nocapture
```

| change | what's rebuilt | control side |
|---|---|---|
| a cue's value | the lights, whole | 133 ms |
| the tempo | the lights, whole | 135 ms |
| the Song master | the lights, whole | 131 ms |
| the DMX rate | the lights, whole | 130 ms |
| GO by hand (first) | the hand's player | 17 ms |
| go to a cue by hand | the hand's player | 9 ms |
| release the hand | nothing (an empty player) | 0 ms |

Every change but a hand command rebuilds the lights whole; most of the
131 ms is sizing the arena (evaluating each cue's first frames once, on a
copy) and landing each cue's player. The tick takes a build before the
next frame it evaluates, so a change is in the **next frame evaluated**
after the build is handed over (`tests/edit.rs`: an edit at 2:00 of Bye
Bye Bye is in the first frame evaluated after it, on the wire in the next
block's first sample). Cheaper later, if needed: the master and the DMX
rate as messages to the tick instead of builds; a cue edit rebuilding only
the landed players from that cue on.

### No allocation, under load

`show-engine/tests/no_alloc.rs`: Bye Bye Bye at Norco evaluated inside the
processor (so every frame on the counted thread), 28,557 blocks of 256
(152 s of show, jumping back every 10 s and stopping for a second in
every 10) with no allocation or free, while another thread made 13 edits
(each a whole build: cue values, the master, the DMX rate) and 40 hand
commands (GO, go to, pause, resume, back, release), and four threads
spun on the CPU. The loop stops on counts, not time.
`lighting-item-player/tests/no_alloc.rs`: the same for lighting items,
while 533 edits were built and handed over.

## "No block over budget" moves to the perf run (2026-12-02, rw/full-pass)

`cargo test` no longer asserts real timings (`project.rs`'s meter test,
the engine CLI's and the app's): a debug build on a busy machine made them
noise, and the rule that counts a block over (its time against its length
at its rate) is tested with given numbers in
`apps/studio/engine-assembly/src/tests/graph/meters.rs`. The claim itself is this run's,
with its bound: **in the release profile, rendering offline, no
processor's block takes longer than the block lasts** (the wake-up
lateness meter aside: offline, nothing wakes).

Measured on thebattleship (Ryzen 9 9950X3D, 32 threads), at `586e44895`
plus this branch, **with the machine busy**: load average 51 to 61 from
other builds the whole time.

| Run | Rendered 180 s in | Graph: peak block load, longest block | Blocks over | Result |
|---|---|---|---|---|
| 1 | 3.3 s with the build | 79% (one track's audio items, 4.2 ms) | 0 | pass |
| 2 | 2.07 s, 87x real time | 216%, 11.5 ms | 1 (graph) | fail |
| 3 | 2.01 s, 89x | 473%, 25.2 ms | 4 (graph) | fail |
| 4 | 1.78 s, 101x | 98%, 5.2 ms | 0 | pass |

Command: `cargo test --release -p studio-engine --lib perf:: -- --ignored --nocapture`.

So at load 50+ on 32 threads the bound fails about half the time, by the
whole graph block (the thread descheduled), never by one processor's own
work (mean 2.9 to 3.2 µs a block for a track's audio items, 0.1 µs for a
fader). It's a claim for an idle machine: run it on one, and add the row.

## The view bench: a one-line edit to a rebuilt bench (2026-12-01)

THEBATTLESHIP, warm (kache), load average 20 to 55 from other work, so
medians of 4 to 5 runs. Each run is a real edit, a value flipped in source:
a ruler `font-size` in `timeline-view`, `EDGE_PX` in `timeline-view-model`.
`apps/view-bench/edit-loop.sh <package> <view|model> <runs> [cargo flags]`, run
from the workspace root, makes the edit and times `cargo build -p <package>`.

| Edit in | Built | Crates rebuilt | Median |
|---|---|---|---|
| `timeline-view` | `view-bench` (dev profile) | 3 | 5.0 s |
| `timeline-view` | `view-bench`, `just bench` (opt-level 0 for the 4 crates near the view) | 3 | 2.9 s |
| `timeline-view-model` | `view-bench` (dev profile) | 5 | 8.0 s |
| `timeline-view-model` | `view-bench`, `just bench` | 5 | 3.4 s |
| `timeline-view` | `studio` (dev profile) | 2 | 5.1 s |

The chain editor (`view-bench signal --fixture <guitar | vocal | synth>`),
on the Mac (airlock, Apple silicon, warm, load average 7 to 14), dev
profile, medians of 4: a pane width in `signal-view`, a new layer's gain
in `signal-view-model` (`edit-loop.sh view-bench signal|signal-model 4`;
the script now times and edits the same way on macOS and Linux).

| Edit in | Built | Crates rebuilt | Runs | Median |
|---|---|---|---|---|
| `signal-view` | `view-bench` (dev profile) | 3 | 4.05, 3.21, 3.80, 3.09 s | 3.5 s |
| `signal-view-model` | `view-bench` (dev profile) | 4 | 3.96, 2.70, 2.71, 2.99 s | 2.85 s |

The MIDI editor (`view-bench "midi editor"`, or `midi`, on the `midi`
fixture), THEBATTLESHIP, warm, load average 12 to 20 from other work: a
note label's font size in `view.rs`, `EDGE_PX` in the editor's own model
(`model/gesture.rs`, in the same crate: the view and its model are one
crate, `midi-editor-view`). `edit-loop.sh view-bench midi|midi-model 4`;
the opt-level 0 row adds `--config profile.dev.package.<crate>.opt-level=0`
for `midi-editor-view`, `view-shell` and `view-bench`.

| Edit in | Built | Crates rebuilt | Runs | Median |
|---|---|---|---|---|
| `midi-editor-view` (`view.rs`) | `view-bench` (dev profile) | 3 | 5.08, 3.50, 4.15, 11.67 s | 4.6 s |
| `midi-editor-view` (`model/gesture.rs`) | `view-bench` (dev profile) | 3 | 5.71, 4.16, 4.10, 3.62 s | 4.1 s |
| `midi-editor-view` (`view.rs`) | `view-bench`, opt-level 0 near the view | 3 | 4.16, 6.80, 5.06, 3.02 s | 4.6 s |

`cargo build -p view-bench --timings` for one `timeline-view` edit:
`timeline-view` 4.1 s, `view-shell` 1.3 s, the binary with its mold link 1.35 s.
Compiling the view's own crate is most of it, so opt-level 0 there is the cut.

Units compiled from clean (`cargo build -p <p> --message-format=json`,
counting `compiler-artifact`): `view-bench` 628, `view-bench-join` 696, `studio` 1,134.

## The arrangement drawn by the pack's Frame pages (2026-12-01, rw/frame-arrangement)

Thebattleship, the `test` profile (optimised, with debug info), shared with
other workers (load in brackets). One frame is a wheel notch (or a playing
tick) through Blitz headless: the event, Dioxus's render, style and layout
(`view-test`'s `tick`); the CPU paint (`vello_cpu`) is measured on its own.
1600×900; golden is the golden session (13 tracks); 100 tracks is
`view_fixtures::stress(100, 10)` (ten items a track). Before is
`origin/rewrite` at cfb9469be (the view drawn in code), with the same bench
file; medians of 60 frames (paint: of 10).

```text
$ cargo test -p timeline-view --lib tests::themes::frame_times -- --ignored --nocapture
```

| | before (load 15, 17) | Frame pages, first cut (load 41, 36) | with the page cache (load 16) | with the cache, culling and lean SVG (load 21) |
|---|---|---|---|---|
| golden, scrolling | 11.9, 10.9 ms | 29.6, 18.6 ms | 11.3 ms | 8.5 ms |
| golden, playing | 1.0, 0.9 ms | 1.9, 1.1 ms | 1.1 ms | 0.7 ms |
| golden, CPU paint | 79, 67 ms | 96, 72 ms | 68 ms | 64 ms |
| 100 tracks, scrolling | 89, 92 ms | 205, 171 ms | 123 ms | 69 ms |
| 100 tracks, playing | 11, 16 ms | 36, 26 ms | 32 ms | 2.5 ms |
| 100 tracks, CPU paint | 60, 60 ms | 73, 64 ms | 64 ms | 55 ms |

What it cost and what fixed it:

- **First cut**: every render drew every page again (108 page instances a
  frame on golden, 1,229 at 100 tracks: every lane, grid line, ruler bar,
  chip and track panel row, and every item, whose props hold a fresh click
  closure each render), about 30% of a frame; and the SVG was large (17-digit
  numbers, an identical clip path around every bound node).
- **The page cache** (`timeline-view`'s `painted::PageCache`): a drawing is
  kept by everything it depends on (the look, the page, its size, its fields,
  its key and what its slots hold: an audio item's waveform by a hash of its
  points), so an unchanged instance costs a lookup. Golden back to parity.
- **Culling and lean SVG**: the live view now hands its canvas the visible
  window (the canvas already culled to one; the live view never passed it),
  and the SVG writer shortens numbers and drops a clip that covers the whole
  instance. Now faster than before at both sizes.

What Frame could do instead (sent to the Frame worker): keep an instance's
recorded picture per static field set itself (the cache above is the host
doing it), keep rectangles as rectangles through `Canvas`, and not wrap each
bound unit in its own clip.

### On Frame 52a3555e (kept pictures, slot arguments), and where a frame goes

Same bench and machine, load 11. "Page drawing" is Frame's `record_slots`
and `live` plus the SVG canvas, timed around each drawing (a probe, not
kept); the rest of a frame is Dioxus re-rendering the canvas and Blitz
diffing, styling and laying out the inner-HTML SVG.

| | frame, median | pages a frame | page drawing a frame |
|---|---|---|---|
| golden, scrolling (page cache on) | 10.5 ms | 74 from the cache, 1.8 drawn | 0.16 ms |
| golden, scrolling, cache off | 15.3 ms | 76 drawn | 4.5 ms (59 µs a page) |
| 100 tracks, scrolling (cache on) | 68 ms | 400 from the cache, 2 drawn | 0.07 ms |
| 100 tracks, scrolling, cache off | 104 ms | 402 drawn | 32 ms (80 µs a page) |
| 100 tracks, playing (cache on) | 2.5 ms | | |

So with the cache, the pages are about 0.1% of a frame; what's left is the
view re-rendering on a scroll and Blitz's work over the SVG nodes (Frame's
#51, one paint node per view, is the lever; rect primitives and fewer
clips, #6, cut the nodes). The code-drawn view on the same bench: golden
10.9 to 11.9 ms, 100 tracks 89 to 92 ms scrolling and 11 to 16 ms playing.

On Frame a645669 (rectangles and rectangle clips through `Canvas`, written
as `<rect>`; repeated clips gone at the source), load 13: golden 8.5 ms
scrolling, 0.6 ms playing; 100 tracks 65 ms scrolling, 2.5 ms playing.

## The whole window while scrolling: the page kept (2026-12-02, rw/studio-running)

Measured on airlock (Apple M4, 10 cores, macOS, idle), release, the app's
Session screenset (the arrangement over the mixer) at 5120x1440 on 103
tracks of 40 items, 60 wheel notches a phase, a frame each:
`cargo test -p view-test --test frames --release -- --nocapture`. "Page
painted" is how many frames changed the page (a restyle or a scroll): a
real window paints the whole page for those, and for the rest keeps it and
repaints only the canvas's composited layer (blitz-shell's `layers_only`).
The headless window always paints the whole page, so "scene" here is the
whole page's, an upper bound on a kept frame.

| Phase | Blitz 9cac4953: median (layout, scene), page painted | Blitz b72a8603 |
|---|---|---|
| scroll down | 2.35 ms (0.19, 2.16), 60 of 60 | 1.89 ms (0.02, 1.87), 0 of 60 |
| scroll up | 2.30 ms (0.19, 2.11), 60 of 60 | 1.78 ms (0.02, 1.75), 0 of 60 |
| scroll across | 2.40 ms (0.19, 2.21), 60 of 60 | 1.85 ms (0.02, 1.83), 0 of 60 |
| zoom in | 2.09 ms (0.19, 1.90), 60 of 60 | 1.57 ms (0.02, 1.55), 0 of 60 |
| zoom out | 2.29 ms (0.21, 2.08), 60 of 60 | 1.85 ms (0.02, 1.83), 0 of 60 |
| rows taller | 3.02 ms (0.52, 2.50), 60 of 60 | 2.74 ms (0.11, 2.63), 12 of 60 |
| rows shorter | 5.53 ms (1.43, 4.10), 60 of 60 | 5.14 ms (0.36, 4.78), 20 of 60 |

Before b72a8603 no frame could keep the page: nodes Dioxus keeps outside
the document (its templates) held damage the clearing walk never reached,
and `resolve_damaged` counted every node, so every frame said it was
restyled (66 such nodes in this window). The rows zoom still renders the
whole arrangement each notch (4 renders in 4 notches,
`a_scroll_or_a_zoom_renders_nothing_but_the_canvas`), over the 2.7 ms
budget: next.

In a real window (airlock, macOS, 2560x1319, `view-bench session --fixture
stress` in release with `FTS_FPS_LOG=1`, the wheel turned over the lanes
by cua-driver, about two notches a second): 8 to 10 of each second's 11 to
13 frames reuse the page ("layers only"); the rest paint it, about 10 ms
each, for two reasons the layers log names: the item under the pointer
changes as the lanes move (the items' DOM hit boxes), and the view, at rest
120 ms after a notch, renders again and restyles the items' DOM. Both are
the moving DOM the one contained widget removes.

After the arrangement's lanes, items, take lanes, comp areas and envelope
lanes stopped being DOM (2026-12-02, rw/studio-running, the same command
and machine): scroll and zoom unchanged (1.78 to 2.18 ms, page painted 0
of 60); the rows zoom, which still renders the arrangement each notch,
2.27 ms taller (was 2.74) and 2.92 ms shorter (was 5.14), its longest frame
9.2 ms (was 32.5).

With nothing of the arrangement left in the DOM but a static input surface
(the track panel, ruler, bands and everyone's presence painted by the
canvas; 2026-12-02, rw/studio-running, `cargo test -p view-test --test
frames --release -- --nocapture`, airlock M4, 5120x1440, 103 tracks), the
page is kept on every frame of every move, rows included, and both frame
tests pass:

| | median (layout, scene) | 99% under | longest | page painted |
|---|---|---|---|---|
| scroll down | 1.61 ms (0.01, 1.60) | 1.74 | 1.74 | 0 of 60 |
| scroll up | 1.47 ms (0.01, 1.47) | 1.53 | 1.53 | 0 of 60 |
| scroll across | 1.56 ms (0.01, 1.55) | 1.70 | 1.70 | 0 of 60 |
| zoom in | 1.30 ms (0.01, 1.29) | 1.99 | 1.99 | 0 of 60 |
| zoom out | 1.45 ms (0.01, 1.44) | 4.51 | 4.51 | 0 of 60 |
| rows taller | 1.84 ms (0.02, 1.81) | 5.44 | 5.44 | 0 of 60 |
| rows shorter | 1.77 ms (0.02, 1.75) | 15.83 | 15.83 | 0 of 60 |

The longest rows-shorter frame is the first one: the rows coming on screen
recorded once (11331 commands, against 5003 to 6334 on the others).

Those rows numbers hid the frame's work: the harness ran the handlers and
renders before it started timing. Timed (`FrameCost::work`, now part of
`cpu()`), each rows notch rendered the whole arrangement: 21.3 ms of work,
a 22.9 ms median. Scroll and zoom do no work (0.00 ms): they move the
canvas alone.

The rows' zoom then became the view's (`timeline::View::rows`, the action
`timeline.set_rows`), moved here first like scroll and zoom
(`timeline-view/src/moving.rs`). The canvas draws the rows taller at once
(`arrangement_canvas::Plan`). Past the frame's 2 ms recording budget, a
page's last recording stands in, stretched. While the rows move, a track's
head always stands in, because laying `tcp.row` out at a new height costs
about 3 ms (0.19 ms at a size it has seen). Same command and machine, every
phase 0.00 ms of work and the page kept:

| | median | longest | the frames that move the rows |
|---|---|---|---|
| rows taller | 1.35 ms | 3.46 | 2.35 to 3.46 ms (12 notches to the most, 3x) |
| rows shorter | 1.42 ms | 13.81 | 2.47 to 4.22 ms; 13.81 once, when about 40 rows come on screen for the first time |

The medians are of 60 notches, most of them at the limit, where nothing
moves; the moving frames are the third column. Once the wheel rests (120 ms),
the view renders once at the new height (about 21 ms) and records the
heads (about 3 ms, then 0.2 ms each).

Items are now recorded at their size on every frame, never a recording
stretched (old Studio resized its boxes on every frame; only waveforms
built from new detail waited). The zoom costs the same (1.53 ms in, 1.64
ms out). Rows shorter's longest frame is 18.87 ms, when rows come on screen
for the first time.

### On the screen (2026-12-02, airlock, 2560x1440 at 144 Hz)

`view-bench arrangement --fixture stress` (release, `FTS_FPS_LOG=1`; it
now opens fullscreen), the wheel posted through CoreGraphics at 3 ms
intervals (about 330 notches a second), Ctrl for zoom, Alt for rows:

| | frames a second | frame, mean | worst | page kept |
|---|---|---|---|---|
| scroll | 112-116 | 4.0-5.8 ms | 8-19 ms | all but 1 a second |
| zoom | 108-115 | 1.2-5.4 ms | 7-16 ms | all but 1 a second |
| rows | 105-116 | 4.5-6.2 ms | 8-12 ms | all but 1 a second |

- The shell paces frames to `FTS_MAX_FPS`, 30 unless it's set, and nothing
  sets it, so as shipped every window draws at most about 34 frames a
  second. These runs set `FTS_MAX_FPS=0` (unpaced); 240 gave the same.
- At a quarter of the pixels (1280x720) the rate was the same (110-117), so
  the ceiling isn't the GPU's fill. It's not found yet.

### The screen at its full rate (2026-12-02, airlock, 2560x1440 at 144 Hz)

`/tmp`'s wheel driver posting about 330 notches a second over `view-bench
arrangement --fixture stress` (release, fullscreen, `FTS_FPS_LOG=1`):

- Old Studio drew the same way (a Blitz custom widget, vello, vsync at
  latency 1) and its notes say about 105-120 fps. It kept a 4 ms ticker
  asking for frames "while anything moves".
- Unpaced, a scroll drew 119-122 fps with vsync: a frame was asked for only
  when an event changed something, so a refresh now and then found none
  waiting. With `FTS_FORCE_REDRAW=1` it drew 142-144 fps with vsync, and
  259-410 without (`FTS_PRESENT=immediate`).
- Now the canvas asks for a frame at every refresh for 150 ms after the view
  last moved (old Studio's ticker): a scroll draws **140-143 fps with vsync**,
  every refresh.
- Blitz 8ad7c624: desktop windows are unpaced unless `FTS_MAX_FPS` says (it
  was 30 unless set). Frame 68abcf5: a page laid out at a new size is 10x
  faster (`tcp.row` 3.04 to 0.29 ms), so a track's head is always recorded
  at its height through a rows' zoom, never stretched.

Without vsync (`FTS_PRESENT=immediate`), what the arrangement can do:

| | frames a second | frame, mean | worst |
|---|---|---|---|
| scroll | 401-433 | 2.1-2.3 ms | 8.7 ms |
| zoom | 259-364 | 2.6-3.7 ms | 12.8 ms |
| rows (heads always exact) | 266-402 | 2.3-3.6 ms | 27.4 ms, rows coming on screen |

### The mixer as one painted widget (2026-12-02, airlock, 2560x1440 at 144 Hz)

`view-bench mixer --fixture stress` (release, fullscreen, `FTS_FPS_LOG=1`),
scrolled sideways about 330 notches a second:

| | before (strip elements, native scroll) | after (`mixer-canvas`) |
|---|---|---|
| no vsync (`FTS_PRESENT=immediate`) | 109-111 fps, 7.4 ms, page painted every frame | 300-344 fps, 2.8-3.3 ms, page kept |
| vsync | not measured | 141-145 fps (every refresh) |

A strip's page is recorded once for its fields that don't move
(`Values::static_key`); its meters, fader and buttons are painted live
over it each frame (`Pages::live`). A meter moving, the pointer's hover
and a sideways scroll all repaint the mixer's own layer, never the page.

## The MIDI editor at 100,000 notes (2026-12-03, rw/midi-editing, #899)

THEBATTLESHIP, release, headless through Blitz (the event, Dioxus's
render, style and layout; "paint" a CPU raster of the window, separately),
1600x900, the `midi` fixture's item given generated notes (sixteenths,
eight at a time, over five octaves). Load average 25 to 45 from other
workers' builds. `cargo test -p midi-editor-view --release --lib
tests::frames:: -- --ignored --nocapture --test-threads 1`.

A frame's host work (a wheel notch, then the render it asks for), median:

| notes | before: scrolled, 51 on screen | after | before: all fitted on screen | after |
|---|---|---|---|---|
| 1,030 | 2.29 ms | 0.49 ms | 2.24 ms | 2.21 ms |
| 10,030 | 24.83 ms | 0.59 ms | 22.83 ms | 2.66 ms |
| 100,030 | not run | 0.44 ms | not run | 2.20 ms |

Before, every render read every note's field, spelt every note, made page
fields for every note and every bar of the ruler, and summed every note's
end. After: the item is read once while its fields are shared and only
the changed fields after (`MidiItem::reread`); spellings, a note index
(`model::index`, O(log n) plus what's found) and the content's end are
kept with it; the sheet, the geometry and the ruler get what's near the
screen. The CPU paint (the test raster, not the window's GPU) is 22 to
26 ms scrolled at every size, 43 to 49 ms with everything on screen.

At 100,030 notes (`frames::bulk_times`): open 94-98 ms; reading the item's
fields 14.6 ms; a one-note change read again 26.1 ms (one field decoded:
the rest is the content's copy and the fields compared); `quantize_to` on
every note: the rule 8.9 ms, its fields written 50.1 ms, the whole edit
run through the editor's host and drawn 125 ms; a marquee over four bars
through the index under 1 µs (a scan of every note 0.52 ms).

The owner's targets (#830, decision 11) against these: frame host work
under 2 ms at 100k with 2k visible (0.44 ms with 51 visible, 2.2 ms with
every note fitted); bulk quantise of 100k under 100 ms (59 ms for the
rule and its fields, 125 ms with the document and the redraw); open under
300 ms (94-98 ms).

Dragging (2026-12-31, on airlock, an M4 Mac mini, release, the same command
and window): a move of the pointer reads the notes near the screen and the
ones held, not the whole item. A frame's host work, median of 30:

| notes | one note dragged: before | after | a tenth of them all dragged: before | after |
|---|---|---|---|---|
| 1,030 | 0.52 ms | 0.45 ms | 0.50 ms | 0.44 ms |
| 10,030 | 1.13 ms | 0.44 ms | 1.20 ms | 0.62 ms |
| 100,030 | 8.51 ms | 0.43 ms | 9.81 ms | 3.00 ms (10,000 notes held) |

The same run scrolls 100,030 notes in 1.89 ms with every note fitted and
0.44 ms zoomed in. Notes too narrow to tell apart are drawn as runs
(`midi-editor-view`'s README, "Long items").

A one-line edit of the editor (`edit-loop.sh view-bench midi 4`, a tool
bar button's padding in `view.rs`, now that the notes are the pack's):
5.97, 8.78, 3.61, 3.31 s, median 4.8 s, 3 crates (`midi-editor-view`,
`view-shell`, `view-bench`), load average 25 to 38.

## Automation: the fader walks a cursor (2026-12-04, rw/automation, #1097)

Measured on voyager (the owner's MacBook, Apple silicon) **with the machine
busy**: load average 8.8 (1 min) to 15.9 (15 min), GigPerformer running.
A strip fader, 256-frame blocks at 48 kHz, ten seconds played, all five
lanes moving (volume, pre-FX volume, pan, pre-FX pan, mute), slow
start/end segments. "Searching every frame" is the per-frame
`curve::value_at` the fader used before, timed alone (no buffers); the
first column is the whole processor.

| Points a lane | Through the processor (cursors) | Searching every frame (before) | Command |
|---|---|---|---|
| 2 | 6.63 µs a block | 6.63 µs a block | `cargo test --release -p strip-fader --test automation -- --ignored --nocapture cost_per_block` |
| 8 | 7.77 µs | 8.37 µs | same |
| 64 | 8.18 µs | 13.26 µs | same |
| 4,096 | 8.34 µs | 30.82 µs | same |

The cursor's cost hardly moves with the number of points; the search's
grows with its logarithm and the cache misses. To be measured again on
thebattleship with the machine quiet.

## Per-frame lighting effects: allocations a frame

What one warm frame of a per-frame effect allocates on the lighting tick,
sixteen fixtures, counted by the allocator over 200 frames (debug build;
the counts don't depend on the profile). Before: every frame made its
fixtures, cells, `ctx`, each fixture's Luau tables and the params again,
and named each attribute through serde. After: those are kept between
frames and made again only when what they came from changes.

| Effect | Before | After | Command |
|---|---|---|---|
| Luau `frame` function | 88.3 | 17.4 (the table the script returns) | `cargo test -p effect-library-folder --lib tests::frame_allocations -- --nocapture` |
| phaser | 68.0 | 0 | same |

## Listening and a song's analysis (2026-12-07, `rw/agent-analysis`)

thebattleship, the test profile (optimized, debuginfo), other builds running.
24 stereo 24-bit tracks of 3 minutes, one point listened to. Command:
`cargo test -p studio-engine --lib render::how_fast_a_listen -- --ignored --nocapture`.

| What | Before | After |
|---|---|---|
| `listen.listen`, one point, 10 s | 1.16x real time (8.6 s) | 14 to 16x (0.63 to 0.70 s) |
| `listen.listen`, one point, the whole 180 s | 12.4x (14.5 s) | 28 to 32x (5.7 to 6.4 s) |
| `listen.analyze_song`, first time (read from the files) | 7.4 s (one thread) | 0.80 s (a track a thread) |
| `listen.analyze_song`, again or from `<song>.analysis.json` | | 0 ms, `cached: true` |

The cause (`perf record --call-graph dwarf`): every listen builds a fresh
offline copy of the song, and its players decoded **every** item's file
whole (`FileStore::load` → hound, about 45% of the samples) though one
track was soloed. A copy now drops the items and effects of every track
the mixer's solo rule silences (`mixdown.rs: silent_items`), so it reads
and hosts only what's heard. In a real session the silent tracks'
plug-ins, made and loaded per copy, were the rest.

## The graph's workers: hot between depths (2026-12-07, `rw/voyager-audio`)

voyager (a Mac at rehearsal) stuttered at 256 frames with a mean block of
3.16 ms against 5.33 ms, most of the audio thread's busy time spinning in
`graph_engine::pool::Pool::run`. Every depth of every block woke every
worker from park (an `unpark` call each, on the audio thread) and the
workers parked again straight after; a worker's wake-up latency (tens of
microseconds on macOS) is longer than most depths, so the audio thread spun
for a step a late worker had claimed. Now a worker stays hot for 50 µs
after a job (the gap to the block's next depth) and the audio thread wakes
only parked workers, only as many as the job needs beyond the hot ones.

thebattleship (Linux, load average 27 to 64 on 32 cores: noisy), release,
3 workers, 12 depths of 4 steps of 20 µs a block, 400 blocks a period
apart (the ideal on 4 threads: 240 µs). Three runs each. Command:
`cargo test -p graph-engine --release --lib pool_cost -- --ignored --nocapture`.

| | Mean block | Worst block | Waiting for workers, a block |
|---|---|---|---|
| Before | 472 to 672 µs | 2.4 to 9.2 ms | 140 to 230 µs |
| After | 435 to 462 µs | 1.9 to 2.7 ms | 124 to 142 µs |
| Workers never parked (a bound, not shipped) | 462 to 464 µs | 1.9 to 4.1 ms | 128 to 146 µs |

Keeping the workers hot all through a block does no better here, so on
Linux what remains is the machine's load and steps queued behind one
another on a claim, not wake-ups; macOS's wake-ups and `unpark` calls cost
more, so it gains more there. To measure on the Mac: the same command.

## The phone's scroll and menus: frames on the screen's refresh (2026-12-10, `rw/ios-smooth`, Blitz #8)

airlock (M4), studio-ios release, Home's list panned and flung and its
drawer opened and closed by a scripted finger (Blitz's `FTS_BENCH`: 3 pans
up and down of 40 frames, 120 frames of fling after each, 3 drawer
opens and closes). The script, its runners and the interval summary:
`FTS_BENCH="$(cat bench-script.txt)" FTS_BENCH_OUT=out.csv ./target/release/studio-ios`
with `bench-script.txt` =
`wait 150;mark pan;down 200 600;move 0 -12 40;up;mark fling;wait 120;mark pan;down 200 250;move 0 12 40;up;mark fling;wait 120;…;mark menu-open;tapsel .menubtn;wait 50;mark menu-close;tap 380 450;wait 50;…;quit`.

What a frame costs (macOS window, 402x874 at 1x, `FTS_PRESENT=immediate`),
p50 / p95 ms, the same before and after: style and layout 0.01 / 0.05,
scene encode 0.2 / 0.4, Dioxus updates 0.01 / 0.05 (1.3 at most, a
drawer's open), render (GPU submit and the drawable) 2 to 4 / 5. A
scroll re-renders no component and relays nothing out: the frames were
never the cost.

When the frames come (iOS 27 Simulator, iPhone 17 Pro, a 60 Hz screen;
the interval between frame starts, p50 / p95 / max ms, and refreshes
missed). Before: `FTS_NO_VSYNC=1` (Blitz's old pacing: a sleeping
thread's timer, and an animation's next frame no sooner than the last
one's cost after it). After: a `CADisplayLink`.

| | Before | After |
|---|---|---|
| Pan | 18.1 / 23.0 / 34.7, 10 missed | 16.7 / 16.8 / 18.3, 0 |
| Fling | 18.4 / 25.1 / 56.2, 39 | 16.7 / 17.9 / 43.1, 2 |
| Drawer opening | 19.0 / 38.8 / 49.4, 28 | 16.7 / 16.7 / 17.9, 0 |
| Drawer closing | 17.3 / 36.4 / 64.6, 21 | 16.7 / 16.7 / 17.7, 0 |

The macOS window was steady before and after (~144 Hz, 6.9 ms p50,
no refresh missed): the desktop asks winit for frames; only iOS paced
them itself. Not measured here: the phone's own GPU at 3x (1206x2622),
and compositing's gain on the stage's page (no layer forms on macOS, and
the Simulator never composites).

## Stereo compressor (2026-12-19, battleship)

Each style processed 4,000 stereo blocks of 128 frames at 48 kHz after
50 warmup blocks. The preset used 4 ms lookahead, auto release, Tube drive,
a 100 Hz sidechain high-pass, a 3 kHz bell and 85% wet mix. Linux thread CPU
time excludes time waiting to run. Elapsed time includes that wait. These
are averages for one instance on a busy Ryzen 9 9950X3D.

| Style | Oversampling | CPU µs/block | Elapsed µs/block | One core |
|---|---|---:|---:|---:|
| Vocal | Off | 40.62 | 44.01 | 1.523% |
| Vocal | 2× | 87.11 | 92.12 | 3.266% |
| Vocal | 4× | 174.64 | 186.30 | 6.549% |
| Vocal | 8× | 352.09 | 373.72 | 13.203% |
| Pumping | Off | 37.44 | 40.78 | 1.404% |
| Pumping | 2× | 86.19 | 96.01 | 3.232% |
| Pumping | 4× | 160.44 | 168.95 | 6.016% |
| Pumping | 8× | 310.70 | 323.74 | 11.651% |
| TTM | Off | 74.89 | 77.21 | 2.808% |
| TTM | 2× | 167.41 | 177.23 | 6.278% |
| TTM | 4× | 330.28 | 347.43 | 12.385% |
| TTM | 8× | 666.11 | 710.36 | 24.979% |

```sh
direnv exec . env CARGO_BUILD_JOBS=4 systemd-run --user --scope -p CPUWeight=5 -p IOWeight=10 -p CPUQuota=400% -- nice -n 19 cargo test --release -p dynamics-dsp bench_pro_c_cpu_cost -- --ignored --nocapture
```

## Drum gate (2026-12-19, Battleship)

`cargo test --release -p gate-engine drum_cpu -- --ignored --nocapture`
processed 100 seconds of stereo audio with a stereo external key in 0.208 s
(43.4 ns per stereo frame). Toms, 48 kHz, 256 frames per block, one
processor in the test rig. Wall time at idle priority with other builds
running. The test excludes setup and includes the rig's block calls.

`cargo test --release -p gate-engine --lib` counted zero allocator calls
during processing in both styles, across all four modes and every parameter.

## De-esser, stereo at 48 kHz

Run `cargo run --release -p deesser-dsp --example measure`. On Battleship
(Ryzen 9 9950X3D, Rust 1.99.1, idle priority), one run over 480,000 stereo
frames of two high tones with Single Vocal and 5 ms lookahead measured
124.50 ns/frame wide-band and 128.17 ns/frame split-band. Split-band with
2×, 4× and 8× oversampling measured 183.58, 273.54 and 417.38 ns/frame.
These are elapsed times for DSP alone and exclude the host and display.

## Six-band stereo compressor (2026-12-19, battleship)

Release build, 48 kHz, 128 frames, 50 warmup blocks and 4,000 timed
blocks. All six Clean bands process stereo. Thread CPU time excludes
waiting for other work on this shared machine.

```sh
direnv exec . env CARGO_BUILD_JOBS=4 systemd-run --user --scope -p CPUWeight=5 -p IOWeight=10 -p CPUQuota=400% -- nice -n 19 cargo test -p dynamics-dsp --release --locked bench_six_bands -- --ignored --nocapture
```

| Phase | µs per block | One core |
|---|---:|---:|
| Minimum | 118.63 | 4.449% |
| Dynamic | 149.11 | 5.592% |
| Linear | 130.60 | 4.897% |

## Multiband saturation (2026-12-19)

Measured on THEBATTLESHIP in the devenv shell with Rust 1.99.1. Stereo at
48 kHz, 256 frames per block, release build. Each timing averages 200 blocks
after eight warmups. Each added band uses a different profile, with drive
at 65%, dynamics at 25% and tone at 15%. The crossover points are static.
Times include copying a fresh three-tone input. A block lasts 5,333 µs.

| Bands | Off | 4× | 8× | 16× | 32× | Linear phase 4× |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 61.8 | 121.3 | 223.8 | 360.8 | 652.6 | 119.2 |
| 2 | 117.9 | 264.8 | 434.3 | 737.3 | 1426.5 | 253.5 |
| 3 | 168.5 | 406.9 | 646.8 | 1184.4 | 2295.5 | 410.5 |
| 4 | 258.1 | 602.2 | 1000.4 | 1884.6 | 3735.2 | 636.1 |
| 5 | 290.2 | 737.9 | 1246.9 | 2190.5 | 4514.3 | 738.4 |
| 6 | 356.2 | 874.6 | 1443.7 | 2615.1 | 5206.3 | 856.6 |

Times are microseconds per stereo block. The first five columns use minimum
phase. Six active bands at 4× went from 1,253.1 to 874.6 µs (30.2% less
elapsed time, 23.50% to 16.40% of one block). With all six bands bypassed
the 4× path took 105.1 µs. After 210 silent warmup blocks it took 90.9 µs.
At 32× the same active stack consumed 97.62% of the deadline. Reserve that
setting for offline rendering. Idle-priority timings include scheduler delays.

Before optimization, a cycles profile across the benchmark matrix collected
10,490 samples. The oversampled shaper closures accounted for 41.4% and
the antiderivative antialiasing closures for another 21.5% (self samples).
Stereo SIMD now covers polyphase filters, drive and magnetic hysteresis.
The realtime 4× filter delay fell from 73 to 55 samples. HQ retains its
longer filters. To reproduce the profile, use the test executable printed
by the release test below in place of $DSP_TEST.

```sh
systemd-run --user --scope -p CPUWeight=5 -p IOWeight=10 -p CPUQuota=400% -- nice -n 19 perf record -e cycles:u -F 500 -o /tmp/satcycles "$DSP_TEST" bench_cpu_cost_per_band --ignored --nocapture
perf report -i /tmp/satcycles --stdio --percent-limit 1 --no-children
```

The alias test steps a sine through five coherent FFT bins near 3.5, 5.5,
8, 10.5 and 13.5 kHz with 0.85 peak input and 85% drive. Each entry is the
mean in dB of the non-harmonic power below 20 kHz relative to the fundamental.
An 8,192-point Blackman-Harris window excludes the first eight bins and
four bins either side of each harmonic. Aliases coincident with a harmonic
cannot be separated by this measurement.

Each probe uses the final 8,192 samples of 32,768 frames. The last column
gives the largest single-probe residual at 32× HQ.

| Style | Off | 2× | 4× | 8× | 16× | 16× HQ | 32× HQ | Worst 32× HQ |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Warm Tube | −22.64 | −36.73 | −54.69 | −72.54 | −90.00 | −90.03 | −108.26 | −96.20 |
| Heavy Amp | −22.79 | −28.57 | −37.40 | −50.74 | −67.96 | −67.97 | −90.16 | −71.20 |
| Hard Clip | −28.28 | −45.87 | −62.69 | −83.96 | −98.47 | −101.30 | −119.41 | −108.40 |

The same probes on Voyager with the installed Saturn 2 VST3 yielded
−19.53, −62.22 and −84.36 dB for Warm Tube at Off, Good and Superb.
The two processors have different gain laws and harmonic spectra. The
residual includes any deliberate nonharmonic content, so it cannot establish
sound equivalence or rank the overall quality of the two effects.

The optional reference script runs in memory and also measures pan,
dynamics, tone and the first six harmonics across all 28 reference styles.
At +24 dB tone settings, Studio measured 19.84, 23.61, 12.00 and 21.13 dB
at 40, 640, 2500 and 16000 Hz respectively. Saturn measured 20.6, 23.8,
12.0 and 23.5 dB. Both attenuated the opposite channel by 6.02 dB at
half pan. These are spot checks with drive at zero.

```sh
uv run --no-project --with numpy --with pedalboard --python 3.12 features/dsp/saturation/saturation-dsp/tools/reference.py "/Library/Audio/Plug-Ins/VST3/FabFilter Saturn 2.vst3"
```

```sh
CARGO_BUILD_JOBS=4 systemd-run --user --scope -p CPUWeight=5 -p IOWeight=10 -p CPUQuota=400% -- nice -n 19 cargo test -p saturation-dsp --release --lib -- --include-ignored --nocapture --test-threads=1
CARGO_BUILD_JOBS=4 systemd-run --user --scope -p CPUWeight=5 -p IOWeight=10 -p CPUQuota=400% -- nice -n 19 cargo test -p saturation-dsp --release multiband -- --nocapture --test-threads=1
```

### Saturn preset conversion

An in-memory VST3 probe measured all 28 Saturn 2 styles at 48 kHz.
The calibration grid used 200 Hz, peak amplitudes 0.05 and 0.25 and
drive at 20%, 50% and 80%. The original native grid scanned 28 profiles
in five-point drive increments. Ten additional profiles fit H1–H8 by
varying the positive and negative knees, bias, skew, headroom, drive
gain and stage count. The six additional amp trims average the level
corrections at 200 and 800 Hz. Each imported style selects a different
native profile. The importer interpolates drive and level between the
three measured points. Existing saved profile numbers stay unchanged.

A separate 112-case check used 400 Hz, peak amplitudes 0.10 and 0.18,
and 35% and 65% drive. Both sides used zero dynamics. Saturn ran in
Good mode and Studio at 4× with auto gain disabled. The first 12,000
samples settled before measuring the next 12,000. The baseline used
the same selected native profile with unmodified drive and zero trim.

| Median absolute error against the VST3 | Baseline | Converted |
|---|---:|---:|
| Fundamental level | 6.63 dB | 0.91 dB |
| H2–H8 power relative to H1, floored at −72 dB | 5.54 dB | 3.29 dB |

With shared profiles the same validation set gave 1.06 dB level and
4.37 dB distortion error after conversion. Across the 40 cases for
the ten new profiles, the corresponding medians went from 1.78 to
0.55 dB and from 3.23 to 1.53 dB. Individual amp responses can still
differ by more than 6 dB at 400 Hz.

Separately, 77 locally installed files (71 Saturn 2 and 6 legacy)
decoded to native controls. Each prepared at 48 kHz and rendered 8,192
stereo frames of a two-tone input with finite output. All 923 active
slot records mapped, including slot-depth targets. This verifies loading
and rendering. It does not measure equivalence of whole presets,
transient response, modulation timing or musical material.

Run the probe on a machine with a licensed VST3. Supply the resulting
text file and a local preset directory to the test. Neither presets nor
audio are part of the repository.

```sh
uv run --no-project --with numpy --with pedalboard --python 3.12 features/dsp/saturation/saturation-dsp/tools/preset_probe.py "$SATURN_VST3" --amp-midrange > /tmp/sat-amp800
uv run --no-project --with numpy --with pedalboard --python 3.12 features/dsp/saturation/saturation-dsp/tools/preset_probe.py "$SATURN_VST3" --validation > /tmp/sat-validation
SATURN_VALIDATION=/tmp/sat-validation SATURN_PRESETS="$PRESET_DIR" CARGO_BUILD_JOBS=4 systemd-run --user --scope -p CPUWeight=5 -p IOWeight=10 -p CPUQuota=400% -- nice -n 19 cargo test -p saturation-view --features faces -- --include-ignored --nocapture --test-threads=1
CARGO_BUILD_JOBS=4 systemd-run --user --scope -p CPUWeight=5 -p IOWeight=10 -p CPUQuota=400% -- nice -n 19 cargo test -p saturation-dsp --release preset_calibration_grid -- --ignored --nocapture
```

## New project: press to opened (2026-12-20, battleship)

`cargo test` no longer asserts New project's time (`launcher.rs`): inside
the suite, beside every other engine the test program starts, it measured
the machine (423 ms at load ~40). The bound, under 300 ms (#985), is this
benchmark's, run alone.

Measured on thebattleship (Ryzen 9 9950X3D, 32 threads), debug build, at
`cef39ae79`, **with the machine busy** (load average 39 to 51).

| Run | New project |
|---|---|
| 1 | 52.3 ms |
| 2 | 32.6 ms |
| 3 | 35.2 ms |

Command: `cargo test -p studio --lib -- --exact tests::launcher::new_project_opens_within_its_bound --ignored --nocapture`.

## Keyflow typing: key to page, in the release web build (2026-12-21, battleship)

Each keystroke's time, in the page, from the browser's own time stamp for the
key to (text) the Text panel's editor showing the letter and (page) the
engraved chart changed and painted. Headless Chrome (software GL), the
release bundle, a made-up chart of 152 bars (and one of 8 for comparison),
**with the machine busy** (load average 28 to 39, so the figures wander by
tens of percent between runs). Medians and 95th percentiles in ms; typed one
key every 250 ms and 30 times, a burst of 12 keys 40 ms apart, and the
palette's chord buttons pressed 30 times on a selected beat.

| 152 bars | Before | After (3 runs) |
|---|---|---|
| Typing, the text, median / p95 | 272 / 331 | 13 to 20 / 26 to 66 |
| Typing, the page, median / p95 | 274 / 356 | 53 to 72 / 325 to 348 |
| Burst of 12 at 40 ms, the text, median | 275 | 10 to 17 |
| Burst, the page, median (ends 480 ms after the first key) | 277 | 775 to 820 |
| Palette press, the page, median / p95 | 265 / 295 | 142 to 238 / 164 to 308 |

| 8 bars | Before | After |
|---|---|---|
| Typing, text / page, median | 14 / 14 | 10 / 10 |
| Palette press, page, median | 13 | 12 to 21 |

What was slow: every key engraved the whole chart (the page, the problems list
and the engraving, each from the text again). What changed: the text is the
chart's once the typing pauses (120 ms; at most 1.5 s into a run of keys) on
a chart of 24 bars or more, so the editor never waits for the page; the
problems list is made once, not by each panel; and the engraving is about
three times quicker (150 bars, native: 108 ms to 36 ms): outlines of glyphs
and text are cut once and written once with a `transform` for each place,
numbers are written without the standard formatter, and the anchors' bar
searches are not a scan of a list for every anchor.

The page's figures here for typing were taken wrongly: the letters went where
they didn't read, so the page didn't change and something over it was timed.
The next section has them measured again.

A palette press on 150 bars still took 140 to 240 ms then; the next section is
what made it 40.

Command: `just web-app-keyflow` then `node tests/web/keyflow-typing.mjs target/dx/keyflow/release/web/public [shots folder]` (prints the JSON, fails when the text's median is over 50 ms, or the page's over 300 ms, or a palette press's over 120 ms: ceilings that catch a regression).

## Keyflow palette press: 152 bars, in the release web build (2026-12-21, battleship)

From the browser's time stamp for the click to the page's drawing changed, and
to the frame after it painted. Headless Chrome (software GL), 20 presses of
the palette's chords on a selected beat of a 152-bar chart (2 pages), both
builds one after the other on the same machine (load average about 20 to 30).
The target was 50 ms.

| | Changed, median | Painted, median / p95 |
|---|---|---|
| Before (keyflow-preview-5) | 129 | 177 / 197 |
| After | 33 | 40 / 46 |

What was slow, and what changed:

- Every page's SVG held the whole chart (900 KB a page), and every page was
  replaced on each press. A page now holds what draws on it (about 180 KB),
  in a piece for each element named by its drawing, and the browser is given
  only the pieces that changed. The 16 pages of the fixture charts and a long
  one, on paper and in a phone's column, drew pixel for pixel as before.
- One press read the same text about 18 times. `read_chart` keeps the last
  three texts it read.
- The chart was laid out as notes for the piano before the page was drawn. The
  player is told once the chart has been left alone for 600 ms, or as Play is
  pressed.
- The paint-tier recording, which a browser doesn't draw, isn't made there.
- With presses this quick, typing is followed after a pause of 80 ms, from 120.

`tests/web/keyflow-typing.mjs` on the same build with the machine very busy
(load average 68), typing in the title so that every letter changes the page:

| 152 bars, median / p95 | |
|---|---|
| Typing at 250 ms, the text | 29 / 51 |
| Typing at 250 ms, the page (80 ms of it the pause) | 239 / 313 |
| Burst of 12 at 40 ms, the text | 42 / 60 |
| Palette press, the page | 64 / 105 |

## Keyflow: an edit in a long chart (2026-12-24, battleship)

A made-up chart of eight-bar sections, one chord changed half way down
(`tests/long_chart_bench.rs`), native, the dev profile, median ms:

| | Read | Lay out | Draw (SVG pieces) | All |
|---|---|---|---|---|
| 152 bars, 5 pages, before | 7.0 | 19.6 | 10.6 | 37 |
| after | 3.9 | 6.7 | 2.9 | 13.5 |
| 480 bars, 16 pages, before | 19.5 | 78.7 | 63.6 | 162 |
| after | 13.4 | 22.1 | 9.4 | 45 |

"Before" was on a busier machine (load 140, against 60): reading, which
didn't change, says how much of the difference is that.

- Each page was drawn by going over the whole chart, and so was the ink that
  spaces its lines: both go over it once now.
- A chord symbol was measured afresh for every bar, several times a bar. A
  style remembers what it measured.
- Keeping the lines an edit left alone was built, and taken out again: it kept
  114 of 120, and copying them cost what laying them out does.

In the browser an edit's other pages keep their elements, and the pause after
a key follows what the last drawing took (30 to 150 ms). In
`tests/web/keyflow-typing.mjs` (load average 60), against the table above:
typing at 250 ms, the page 157 / 289; a palette press, the page 51 / 106.

Command: `cargo test -p engraver --lib -- tests::long_chart_bench --ignored --nocapture`

## Ignition's pages while a song plays (2026-12-24)

airlock (M4, 10 cores), the `test` profile, a release build running beside it
(load 17). One frame at 60 a second through Blitz headless: Dioxus's render,
style and layout, not the paint. *Playing* moves the song's place;
*a light changing* also changes one of the 29 groups every frame, which the
app does far less often. Medians of 120 frames, 19 in 20 in brackets. The made-up
library, so without the 3D stage, the song's progress bar or the arrangement,
which are drawn by their own crates.

```text
$ cargo test -p ignition-pages --lib frame_times -- --ignored --nocapture
```

| page | playing, any size | a light changing, 402x874 | 1194x834 | 1920x1080 |
|---|---|---|---|---|
| Busk | 0.02 ms (0.04) | 1.5 ms (1.7) | 1.1 ms (1.7) | 1.4 ms (1.8) |
| Show | 0.03 ms (0.21) | 0.01 ms (0.21) | 0.01 ms (0.10) | 0.01 ms (0.09) |
| Looks | 0.02 ms (0.03) | 0.19 ms (0.20) | 0.19 ms (0.25) | 0.08 ms (0.21) |
| Looks, groups | 0.02 ms (0.03) | 0.31 ms (0.77) | 0.35 ms (0.78) | 0.36 ms (0.75) |
| FX | 0.02 ms (0.03) | 0.25 ms (0.32) | 0.26 ms (0.33) | 0.10 ms (0.27) |
| Rig | 0.03 ms (0.04) | 0.80 ms (1.4) | 0.65 ms (1.5) | 0.60 ms (1.4) |

## Saved mix on the null clock (2026-12-26)

Thebattleship, Rust 1.99.1, dev profile, 48 kHz, render ahead off.
A private copy with 27 tracks, 116 items, 16 sends and seven inserts.
The null thread received SCHED_FIFO 60 and seven workers received 59.
Use a copy with its own history folder and the original media available.

```sh
cargo build -p studio-engine --bench mix
# Set bench to the mix executable just built under target/debug/deps.
"$bench" --profile dev --session "$copy" --from 77 --warm 3 --seconds 15 --block 128
# Repeat at 256. For each loaded run start this immediately before playback.
stress-ng --cpu 24 --cpu-method matrixprod --timeout 21s &
```

Times are in microseconds. CPU is the host average over playback. Baseline
uses the lightest observed run per size on a shared machine. The clock resets
after warmup. Node means include warmup.

| Frames | CPU | Mean | p99 | Worst | Missed | Worst wake delay | Hall | Compressor each |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 128 | 37.4% | 230 | 382 | 515 | 0 | 48 | 105.98 | 14.4 |
| 128 | 99.3% | 333 | 564 | 1064 | 0 | 201 | 149.94 | 19.02 |
| 256 | 37.5% | 439 | 657 | 868 | 0 | 130 | 211.92 | 26.87 |
| 256 | 99.7% | 625 | 875 | 1004 | 0 | 184 | 291.96 | 37.11 |

An earlier run of the unoptimized mix during concurrent work at 128 frames
missed 249 deadlines. The longest callback took 431.77 ms and the longest
worker wait was 431.13 ms. The graph still has to finish every claimed job.
The later zero-miss runs cannot establish that such stalls are gone.
The complete 48 kHz float print matched byte for byte after both DSP changes.

### Session • worker waits during playback

The 431.13 ms wait above sums time spent waiting across depths of one
block. A master strip meter peaked at 410.95 ms in that run. There was
no scheduler trace then, so the original interval cannot be attributed
to a particular kernel event. A repeat caught a cause of long waits
even well into playback.

On Linux, with the finished 48 kHz mix above and a real Session window,
the null clock ran FIFO 60 and seven workers FIFO 59. No locked pages
were reported. During the 190 s baseline at 256 frames the graph peaked
at 36.025 ms. The clock faulted at monotonic 886405.120462, switched
out 6 µs later and was off CPU for 35.322 ms. Worker 0 faulted at
886529.168463 and switched out 10 µs later for 9.560 ms. Both were
sampled in D state in `migration_entry_wait_on_locked`. This is a wait
for kernel page migration. No major faults occurred in the interval.
Eight of nine one-second intervals with a slow block or late wake
overlapped sampled migration waits, including one at 175 s. CPU use
alone does not identify those stalls.

The mix and reference meters now write their history during construction.
In an isolated run of `LoudnessMeter::live(48000.)` processing 375 × 128
stereo frames per second, counting minor faults in `/proc/thread-self/stat`,
the first three seconds went from 734, 187, 187 faults to 2, 0, 0 with
the same readings. This avoids first-write faults on those buffers.
Pages can still migrate later. The test host permits compaction of
unevictable pages and has one NUMA node.

To repeat, launch `session /path/to/copy.session --null --null-block 128`
or use 256. Add `--serial-audio` for a single-thread comparison. This
removes the worker dependency without abandoning a job that still owns
graph buffers. It may cost more CPU time on the clock. It cannot put a
wall-time bound on the OS descheduling or blocking the clock itself.
Neither option changes the machine settings. Use the mixer dock, start
at 77 s with a 77–106 s loop and the metronome off. Seek to 99 s at
10, 80 and 142 s. Open the vocal EQ at 24, 86 and 157 s and close it
six or seven seconds later. Read `read.get_audio_health` once per second,
starting with a read just before Play. Graph peaks include startup.
Worker peaks are the largest interval reading. Over-budget blocks and
late wakes can overlap. Each playback is a separate run with other work
on the host, so differences between runs are descriptive.

For the trace use `perf record --clockid mono --switch-events -e page-faults:u -c 1 -t "$tids" -o clock.perf -- sleep 192`,
where tids is the comma-separated list of the test process's null device
and graph worker TIDs. Match `perf script --show-switch-events -i clock.perf`
to monotonic samples of each thread's `stat`, `schedstat` and `wchan`
every 10 ms. Shorter waits can fall between samples.

At 128 frames after the meter change, worker 2 faulted in timeline
clearing at 887047.010993, 112 seconds into playback. It switched out
17 µs later for 10.384 ms in the migration wait. Across the surrounding
501 ms, host `/proc/vmstat` counted 277,072 successful page migrations
and 414 compaction stalls. These host counters describe the pressure
on memory. They cannot identify which program caused it.

Measured in milliseconds with a 2.667 ms budget at 128 frames and
5.333 ms at 256. Host busy includes I/O wait. The last two counts
start at Play. The initial read is listed separately below.

| Frames | Workers | Seconds | Host busy | Blocks | Mean | Graph peak | Worker wait | Over budget | Late wakes |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 128 | 7 | 190.13 | 71.7% | 71,298 | 0.336 | 10.976 | 10.691 | 5 | 4 |
| 256 | 7 | 190.14 | 43.6% | 35,652 | 0.513 | 1.132 | 0.900 | 0 | 0 |
| 128 | 0 | 190.12 | 33.8% | 71,296 | 0.404 | 13.758 | 0.000 | 14 | 23 |
| 256 | 0 | 190.17 | 33.7% | 35,656 | 0.783 | 2.408 | 0.000 | 0 | 0 |

Before Play, graph peaks in row order were 1.701, 1.132, 0.532 and
2.408 ms with no late wakes or over-budget blocks. A parallel 256 run
interrupted at 169 s was excluded and repeated in full.

With no workers at 128 frames, the clock itself faulted in the delay
processor at 887822.236034. Four microseconds later it switched out
for 10.357 ms in the same migration wait. The largest sampled runnable
delay in this run was 0.957 ms. The clock took no major faults. The
serial option eliminated worker wait, but this run still missed deadlines
under memory pressure. The two clean 256 runs provide no hard guarantee.

## Closed folders in Session, A12 (2026-12-26)

The test used an isolated 1600 × 1000 loft-dev desktop, Session's default
window, null audio at 256 frames and a scratch copy of set in stone with
32,539 items. The C13 Vulkan layer measured the time between presents.
After setting all 26 folders with `timeline.fold_track`, each run played
for six seconds and then scrolled down and up three times during playback
(ten wheel steps each way, 50 ms apart). The targets from #2161 were
15.23 ms for playback and 22 ms for scrolling at p95.

On the album test host, build with `cargo build -p session-app` through
the build queue, copy the executable to the private test directory and run
`/run/media/Development/scratch/crescendum-album-mixing/a12/speed`.
For ed27fb934d, run `speed8` in that directory for eight seconds of warm-up
after each change of folder state. Both harnesses hold the desktop lock.
Their timing files contain the monotonic
start and end, sample count, mean, p95 and maximum milliseconds.

| Revision | Folders | Playback p95, ms | Scroll p95, ms |
|---|---|---:|---:|
| f5d78f6dc9 | shut | 34.92 / 19.33 | 29.71 / 77.37 |
| f5d78f6dc9 | open | 16.70 / 16.16 | 16.44 / 14.53 |
| ed27fb934d | shut | 17.94 / 26.35 | 20.01 / 33.23 |
| ed27fb934d | open | 17.84 / 18.31 | 22.89 / 25.25 |

On f5d78f6dc9 the second shut scroll had a 961.84 ms maximum. Builds were running on
the host during these measurements. These runs missed the target.

### A12 paired comparison, 2026-12-26

The merge gate compares builds in the same minutes. Build Session with
`cargo build -p session-app` through the queue at 850a651a1e (main when
the run was prepared) and 0134bcabee (A12 on that main). Keep the
executables as `main9` and `branch9` in the private directory above.
Run `./paired P9` and then `python3 analyze9 P9` there. Both programs
used the same 32,539-item copy, 256-frame null clock and full 1600 × 1000
window. Other jobs were running, so the build queue stayed open.

The order was main, branch, main, branch. Each start measured all 26
folders shut, then all open. Each state played for six seconds, then
scrolled ten steps down and ten up five times during playback. That gives
ten full scrolls per build per state. The table gives the median of the
two p95s in milliseconds, calculated before rounding.

| Folders | Activity | Main | A12 | Change |
|---|---|---:|---:|---:|
| Shut | Play | 25.780 | 27.420 | +6.36% |
| Shut | Scroll | 38.035 | 40.280 | +5.90% |
| Open | Play | 28.215 | 25.700 | −8.91% |
| Open | Scroll | 56.415 | 45.270 | −19.76% |

All four medians were within the 10% limit. Both builds had present
intervals over 100 ms in each of the four cases. Main had 29 and A12
had 22. The worst interval was 458.40 ms on main and 235.53 ms on A12.
Shut playback had five such intervals on A12 versus one on main.
The earlier 961.84 ms stall did not recur.

During each second shut run, `perf record -e cpu-clock:u -F 99 -p "$pid" -- sleep 16`
sampled Session. In `perf report --stdio --no-children --percent-limit 0.05`,
the largest symbol was the audio player's `Clip::want` (35.33% main,
30.10% A12), followed by graph pool work (10.63%, 10.53%). No folder
projection symbol reached 0.05%. The median number of new waveform
columns per one-second screen report was zero for both builds. These
samples do not establish the cause of the earlier stall.

### Session window while playing an album song

Use a disposable song copy in a private loft-dev desktop. Start Session with
`--null --null-block 256`, `RUST_LOG=warn,studio::frames=trace`, and stderr
in a fresh log. With the arrangement focused and stopped, run
`python3 scripts/session-smooth.py NAME PID LOG`. Repeat with folders open
and closed. It drives play, scroll and zoom, and fails above 16.7 ms p95
during play or scroll, any gap above 100 ms, missing samples, or an audio
deadline miss. The timestamps are window redraws before idle filtering.
Use `--gestures FILE` for additional song-specific phases, for example
`{"save":["key ctrl+s","wait 2000"]}`. A gesture can change the song.

A40 measurements on the Linux host with 32 logical CPUs used a private 2560×1440
Wayland desktop and the same desktop with a 1600×1000 client. The comparison
build was 4b296048c3. To repeat the full exercise, extend the command above
with mixer, fader drag, undo, mixer close, item drag, save, undo and folder
toggle gestures for the project. Use the control socket for audio deltas and
a Vulkan layer timing consecutive presents for the display numbers. The
default short bench measures consecutive redraw requests, so it can differ
from presentation timing.

The table gives the worst gap in milliseconds during each complete playing
pass, including the transitions between gestures. These runs had different
background loads. Host load limits what can be inferred about speedup.

| Song | Window | Folders | Main | A40 |
|---|---|---|---:|---:|
| Unbreakable Album | 2560×1440 | shut | 1161.5 | 679.8 |
| Unbreakable Album | 2560×1440 | open | 3009.4 | 191.0 |
| Unbreakable Album | 1600×1000 | shut | 953.4 | 161.1 |
| Unbreakable Album | 1600×1000 | open | 2064.6 | 254.4 |
| Check | 2560×1440 | shut | 1091.8 | 161.4 |
| Check | 2560×1440 | open | 1361.4 | 144.4 |
| Check | 1600×1000 | shut | 406.7 | 105.7 |
| Check | 1600×1000 | open | 961.3 | 185.0 |

With the build queue paused for each 2560×1440 repeat, neither song missed
an audio deadline in the measured passes. Unbreakable Album reached
16.35/15.12 ms playback/scroll p95 shut and 16.30/14.90 open. Check reached
16.76/16.31 shut and 16.53/13.69 open. Worst gaps were 87.1 and 97.6 ms
respectively. The separate short bench subsequently passed Check but
failed on Album at 17.23 ms scroll p95 and a 117 ms zoom gap. These results
do not meet the 16.7 ms and 100 ms limits across all runs.

The null device increments its cumulative counter for each callback starting
more than a block late, including while stopped. One pause can delay many
blocks as the clock catches up. Use deltas from `read.get_audio_health`
around the gesture and log the setup period separately. Under concurrent
builds the 2560 Album run had 152 late starts, four during setup. The
longest graph worker wait in the shut-folder edits was 107 ms. Samples
caught real-time workers blocked in page migration. Raising the normal
priority of the window cannot prevent those kernel waits.

## Session release playback and first sound (27 December, battleship)

Run on scratch copies. The mix bench uses Studio's built-in processors and a null
clock. It does not load third-party plug-ins. Pick a section that sounds at the
start. The default starts at 60 seconds, warms for four and measures ten.

```sh
cargo build --release -p studio-engine --bench mix
scripts/session-performance.py "$MIX_BENCH" "$PASS" --block 128 --logs "$LOGS"
```

Use the executable Cargo reports for the bench as `MIX_BENCH` and a scratch
.session file as `PASS`. Omit the block option to print 64, 128, 256 and
512 frames for each file. Add `--check first-sound` for opening through the
first nonzero null output (under three seconds, sampled from the control
thread), or `--check playback` for a worst callback below half a block with
no deadline incidents, streaming shortages or guard underruns. For a long
run choose `--from` on the bench itself or `--start` on the script, and
`--seconds` for the duration. The measured section no longer loops at 60 s.

A36 pass, 128 frames at 48 kHz with guard off, concurrent builds and exports,
release build from 4411cf8e05 with the new counters. Open 12,569 ms, first
sound 12,577 ms. Callback median 522 µs, p99 3,652 µs, worst 54,496.5 µs,
1.68 cores. **47 incidents** covered 181 missed deadlines, with 122
late wakes and 54 graph overruns. Zero clip-blocks short during playback.
Both targets failed under this load. This is a diagnostic run, unsuitable
for comparing small changes.

A miss means wake delay plus callback time exceeded the block duration.
One incident lasts from the first miss through the last consecutive miss.
A callback finishing on deadline ends it. Late wakes and graph overruns
measure different intervals and can overlap. The keeper reports the null
clock's cumulative `missed_callbacks` and `deadline_incidents` as fields
on the device trace. No project identifiers are included.

## Session sampler voices (27 December, battleship)

Run `cd /run/media/Development/scratch/crescendum-a48 && bash shells baseline tuned`
with the saved release binaries. The private harness in that folder uses the
six packs in the drum preset and one large orchestral section in place.
The baseline is 3a56fdba80. A single render thread mixes 100-voice pools
at 48 kHz, 256 frames. The median covers 480 warm blocks per case.
The timed region excludes note setup. These numbers measure the sampler
alone. The active count is checked up to 1,000. All 16 output checksums
matched, including pitched, filtered, envelope and cubic playback.

| Source | Voices | Median ms before | Median ms after | p99 ms before | p99 ms after |
|---|---:|---:|---:|---:|---:|
| Kit | 100 | 0.221 | 0.024 | 0.327 | 0.046 |
| Kit | 500 | 1.177 | 0.158 | 1.648 | 0.311 |
| Kit | 1,000 | 2.380 | 0.302 | 2.919 | 0.849 |
| Strings | 100 | 0.225 | 0.026 | 0.303 | 0.040 |
| Strings | 500 | 1.158 | 0.162 | 1.526 | 0.306 |
| Strings | 1,000 | 2.323 | 0.332 | 2.839 | 0.964 |

At 500 voices a sweeping lowpass was the largest cost. Median time fell
from 3.719 to 0.904 ms for drums and 3.655 to 0.919 ms for strings.
Linear pitch changes fell from 1.119 to 0.674 and 0.683 ms respectively.
Cubic interpolation remained scalar and rose from 1.529 to 1.549 ms and
1.588 to 1.631 ms. Flexible envelopes also remain scalar.

Scheduled attacks took 143.5 MiB for the kit and 178.3 MiB for strings,
half the live allocation. Individual opens with normal filesystem caching
took 469 to 93 ms and 196 to 94 ms. The private Voices.md has the cache
counters, memory figures, checksums and projected throughput by voice count.

## Sound to another machine (28 December, battleship and a virtual machine)

The finished mix over iroh, lossless at 24 bits. Home is battleship at a load
of 40 to 60, the listener a virtual machine on another computer in the same
network. Its speaker is a thread that takes 128 frames when they're due, by
home's clock, not a sound card. The delay is from the engine handing a frame
over at home to that frame leaving the speaker. "Mixing" is the buffer that
starts at 10 ms and grows as the line proves it must, "listening" the one of
1.5 s. The relay is `relay.fasttrackstudio.app`, 95 ms away from both.

Every packet is checked where it's played. **Wrong blocks: none, in any run below.**

```sh
cargo run --release -p sound-link --example measure -- home 80 [relay]
cargo run --release -p sound-link --example measure -- away <id> <address,…> 50 [relay] [listening] [float]
cargo run --release -p sound-link --example measure -- start <id> <address,…> 10 [relay] [listening]
cargo run --release -p sound-link --example measure -- line <lost in 10,000> <ms> <jitter ms> 75 [listening] [float]
```

Battleship to the virtual machine, 50 s each, all at once. A break is a moment
of silence while the buffer learns the line: none is a wrong sample.

| Line | Buffer | Round trip | Delay | Breaks |
|---|---|---:|---:|---:|
| Direct | mixing | 1 ms | 74 ms | 5, 57 ms in all |
| Relay | mixing | 190 ms | 721 ms | 11, 619 ms in all |
| Relay, float | mixing | 189 ms | 223 ms | 10, 123 ms in all |
| Relay | listening | 189 ms | 1,600 ms | 0 |

The relay's mixing delay differs from run to run: 253 ms in the run before.

The real engine at home on the null device, a mix playing with a seek on the
way, 45 s: 26 ms direct and 129 ms through the relay, 4 and 5 breaks. Each
whole second's sum at the listener was held against home's own tape, rounded
to 24 bits: **88 of 88 equal**.

From opening the device's endpoint to the first sound:

| Line | Mixing (10 times) | Listening (6 times) |
|---|---:|---:|
| Direct | 17 to 67 ms | 1.5 s |
| Relay | 0.79 to 0.90 s | 2.3 to 2.4 s |

A bad line made in the process on the idle virtual machine, 75 s each, one
clock at both ends:

| Lost | Round trip | Jitter | Buffer | Delay | Breaks |
|---:|---:|---:|---|---:|---:|
| 0 | 0 ms | 0 | mixing | 17 ms | 2, 7 ms in all |
| 1 % | 0 ms | 0 | mixing | 26 ms | 5, 15 ms in all |
| 0 | 30 ms | 5 ms | mixing | 31 ms | 0 |
| 1 % | 30 ms | 5 ms | mixing | 119 ms | 8, 90 ms in all |
| 0 | 80 ms | 0 | mixing | 54 ms | 1, 4 ms in all |
| 1 % | 80 ms | 0 | mixing | 146 ms | 6, 97 ms in all |
| 1 % | 80 ms | 10 ms | mixing | 168 ms | 8, 111 ms in all |
| 1 % | 80 ms | 10 ms | listening | 1,550 ms | 0 |

It takes 1.6 to 1.7 Mbit/s: 12 to 13 MB a minute.

**Since then** (later the same day): the buffer starts from the round trip,
every packet on a direct line goes twice, a buffer about to run dry plays 10 ms
again with a crossfade, and the first answer brings the last 1.5 s at once.
`line`, 25 s each, before and after on the idle virtual machine:

| Line | Delay | Breaks |
|---|---:|---:|
| Clean | 13 → 27 ms | 1 → 0 |
| 1 % lost, 30 ms, 5 ms jitter | 109 → 84 ms | 5 → 1 |
| 1 % lost, 80 ms | 146 → 233 ms | 5 → 2 |
| 1 % lost, 80 ms, 10 ms jitter | 164 → 172 ms | 6 → 1 |

| First sound | Mixing | Listening |
|---|---:|---:|
| Direct | 22 to 31 ms | 1.5 s → 22 to 33 ms |
| Relay | 0.85 to 0.99 s | 2.3 → 1.3 to 1.5 s |

An hour each, all five at once, before these changes. No wrong sample and
nothing lost at home in any of them. In an hour, once the first minute is over:

| Line | Buffer | Delay | Breaks |
|---|---|---:|---:|
| Clean (made in the process) | mixing | 64 ms | 8 |
| 1 % lost, 80 ms, 10 ms jitter | mixing | 362 ms | 13 |
| 1 % lost, 80 ms, 10 ms jitter | listening | 1,554 ms | 0 |
| Relay | mixing | 792 ms | 17 |
| Relay | listening | 1,595 ms | 0 |

### A phone on a relay's slow line (31 December, made-up time)

A device far away hears the mix while it fetches the song's recordings. Its
line takes 4 Mbit/s with 235 ms there and back, everything for it goes through
the relay in turn, and every few seconds the relay stands still for 75 to 150 ms.
The buffer and the pace are the real ones; the line and the clock are played by
hand, so it's the same every run.

```sh
cargo test -p sound-link --lib slow -- --nocapture
```

| Two minutes | Breaks | Silence | Delay at the end | Longest queue | Recordings |
|---|---:|---:|---:|---:|---:|
| Recordings at 1 MiB/s, a buffer that starts at 69 ms | 4 | 2,155 ms | 2,510 ms | 2,104 ms | 35 MB |
| Recordings that give way, a buffer that starts at 154 ms | 0 | 0 | 270 ms | 100 ms | 27 MB |

One minute with no recordings: 1 break and 290 ms before, none and 270 ms now.
A round trip of up to 150 ms begins with the same buffer as before.

## Layered instruments: a whole kit (28 December, battleship at a load of 30)

Twelve drums of four layers each, two mics a layer: 48 samplers, all twelve
drums struck in the same block, every 20 blocks. A block is 256 frames at
48 kHz: 5,333 us. Three runs; the worst blocks of a run (up to 19 ms) are the
computer's other work, as they come in silent stretches too (1.1 ms, where
the middle block takes 0.04).

```sh
cargo test --release -p sound-layers-engine --lib -- --ignored --nocapture a_kit_of_twelve
```

| Block | At best | The middle one |
|---|---:|---:|
| Nothing sounds | 36 us | 38 to 43 us |
| All twelve struck in it | 1,225 us | 1,341 to 1,963 us |
| They ring on | 301 us | 912 to 1,076 us |

Loading the 48 layers (synthetic packs, short samples): 68 to 213 ms.

### The same kit on recorded sound packs

48 layers again, on a person's own packs (their names are nobody's business:
the test prints numbers only), by export. Four bars, all twelve drums on every
eighth. `PACKS` is a file with one pack's path a line, `OUT` where the sound goes.

```sh
PACKS=packs.txt OUT=kit.wav cargo test --release -p sound-layers-engine --lib -- --ignored --nocapture a_kit_of_real_packs
```

| | 24 packs, two layers each | 48 packs |
|---|---:|---:|
| Loading, one thread | 6.1 to 6.9 s | 3.2 to 3.5 s |
| Loading, six threads | 1.3 to 1.5 s | 0.95 to 1.5 s |
| Memory more once loaded | 1.9 GB | 0.93 GB |
| of it not the packs' own files | 0.98 GB | 0.46 GB |
| A block, the middle one | 394 to 465 us | 375 to 380 us |
| 99 % of the blocks | 1.4 to 8.5 ms | 1.3 to 1.4 ms |
| The worst | 1.7, 2.5 and 18.2 ms | 2.1 ms |

The export is the same byte for byte with one thread and with six. The blocks
were timed while builds were held for 15 seconds, but the computer still had
44 to 48 % of its processors at work: one run of the five went over the budget,
in 31 of its 1,472 blocks. A number from an idle computer is still to come.

### Session Console, 60 moving mixer meters (2026-12-29, THEBATTLESHIP)

`cargo test -p mixer-canvas --lib -- sixty_moving_meters --ignored --nocapture`
records the live layer for 60 visible 86 × 600 strips with a new peak on
each strip every frame. To compare packs in one binary, set `METER_PACK`
to the absolute path of each checkout's `features/ui/themes/fts`.

| Console pack | median frame | p95 frame |
|---|---:|---:|
| 44ef0a611c | 4.38 ms | 6.54 ms |
| Shared fader groove | 2.24 ms | 3.38 ms |

Each value is the median of three runs, 20 warmup frames and 400 timed
frames per run. The optimized test build used the CPU recording path.
The timer excludes feeding the readings, GPU rasterization and presentation.

### Mixer overview

`cargo test -p mixer-canvas --lib -- --ignored overview_cost --nocapture`
updates every track each frame with 12 visible strips at 86 × 600. Two
painters alternate order on each frame. One also records the 1032 × 36
overview using those same readings. After 20 warmup frames, 400 frames
on the development workstation gave these CPU recording times in ms.

| Tracks | Strips median | With overview median | Strips p95 | With overview p95 |
|---|---:|---:|---:|---:|
| 60 | 0.418 | 0.452 | 0.640 | 0.692 |
| 200 | 0.417 | 0.507 | 0.622 | 0.763 |

This excludes meter delivery, GPU rasterization and presentation.

### Session touch racks (2026-12-30, Linux)

`cargo test -p session-touch --lib -- inspector_follows the_foot_goes the_foot_has_only bank_shares stack_shows any_strip_is --nocapture --test-threads=1`

Native headless window with the factory faces, synthetic meter readings and a
16-insert chain. The Inspector run pins another populated strip. Mix keeps
the main strip visible. Each sample covers wheel input, UI work, layout and
scene construction across 60 frames, excluding GPU presentation and network
time. The table gives median / p95 in milliseconds from one run.

| Width (px) | FX | Mix effects | Inspector pair |
| ---: | ---: | ---: | ---: |
| 360 | 1.3 / 1.7 | 7.7 / 10.4 | 2.6 / 7.7 |
| 390 | 1.5 / 2.8 | 8.8 / 10.4 | 2.7 / 3.4 |
| 402 | 1.4 / 2.1 | 9.0 / 10.4 | 2.3 / 3.0 |
| 792 | — | 13.0 / 14.6 | — |

These figures vary with host load. The Mix bank also exceeded 16.7 ms at
p95 on phone widths in an earlier run alongside other tests. A device run
is needed to establish sustained presentation speed.

### Drum plan and playback in a desktop window

Run `cargo test --release -p studio --lib twelve_mics_plan_apply_and_undo -- --ignored --nocapture`.
The test sends a preview and an atomic apply through the window's control
handler. Twelve generated four-minute mic files at 48 kHz have 1,919 marked
attacks alternating between 12 and 20 ms late. The edit made 23,052 item
actions. The offline engine plays a probe across the same attack after every
change. The window uses the desktop arrangement worker. The visual time
ends at the rendered component with the new item rows, before display scanout.
The audio time includes that frame and the offline render, before hardware.

On Linux on 2026-12-30 the plan returned in 316 ms. Plan plus apply took
2.575 s through the control response. History and sync can finish after the
change is visible and audible. Each reversal below waited for confirmation
of the previous one. Times are in milliseconds.

| Action | Arrangement | Through sound |
|---|---:|---:|
| Apply after planning, one run | 17.62 | 20.41 |
| Undo, p95 of 20 | 4.92 | 8.31 |
| Redo, p95 of 20 | 5.27 | 6.91 |

The synchronous engine path alone took 1.498 s to undo and another 2 ms
to render. The desktop path can show and play the retained step before
the document finishes reversing it.

### Input monitoring round trip (2026-12-30, offline)

Run `cargo test --locked -p studio-engine --lib -- input_monitoring:: recording_latency:: --nocapture`.
At 48 kHz the simulated device delays input by 200 frames and output by 400.
Comparing the first returning click against dry playback gave 600 frames
(12.50 ms) in both Always and Automatic at 32, 64, 128 and 256 frames per
block. The compensated mix with a 64-frame delay insert reported 13.83 ms
(664 frames). Automatic selected the direct route at the default 10 ms
budget. The take still aligned with the original click. This measures
software timing with a fixed simulated delay. Physical interfaces vary.

## First personal Undo after reopening

Run `cargo test --release -p project-document --lib -- author_undo_after_restart_of_a_large_song --nocapture`.
The test alternates twenty opens per case from the same generated 25,000-item
snapshot. Both make a fresh window copy. One also selects the returning
person's history, undoes a fader move, reads the level and checks Redo.
Opening ends at the first window document read. This excludes file I/O,
initial device configuration, drawing and the audio device.

On 30 December, first Undo p95 was 1.18, 1.50, 0.71 and 0.67 ms in four
release runs. Median open time without and with the returning identity was
240/244, 228/219, 190/188 and 185/186 ms respectively. Load varied across
runs. The fader uses the short inverse when its original revision still
matches. This timing does not cover structural edits or intervening writes.

## Session with 500 tracks and 2,000 effects (2026-12-30, #993)

Run on an otherwise quiet Linux machine with a release build.

```sh
cargo test --release --locked -p studio --lib five_hundred_tracks_open_edit_save_and_undo -- --ignored --nocapture --test-threads=1
```

The test generates 500 tracks with 100 audio items and four built-in
compressors each. They share one two-second, 48 kHz mono file. The engine
runs offline. The clock starts after fixture creation and engine startup.
All 2,000 effects must be available and the first 4,096 rendered frames
must contain audio. For each of 100 consecutive item mute edits on one
track the timer covers request execution. A 256-frame render drains
pending changes between requests outside the timer. Save waits for the
file. The window can dispatch that work in the background.

| Operation | Release time |
| --- | ---: |
| Open from text | 6.221 s |
| Open through first completed render | 6.351 s |
| Edit median | 372.26 ms |
| Edit p99 | 459.29 ms |
| Synchronous save | 182.48 ms |
| Undo | 493.33 ms |
| Redo | 490.30 ms |

The run used a reserved measurement slot. A build was still running when
the slot began. Open exceeded the five-second target and edit p99 exceeded
five milliseconds. The benchmark does not separate graph work from
document work or measure how long the window blocks on save.

A separate release desktop baseline with the same track, item and effect
counts drew the first project frame in 8.101 s on a 5120 × 1440 display.
During playback the null output at 48 kHz and 256 frames reported three
dropouts. The counter stayed at three during the subsequent edits and
saves, while the late-block count continued to rise. This run used a
generated stereo source on a memory filesystem. Neither run establishes
the load limit on a physical device.

## One active strip meter (2026-12-30, #854)

```sh
cargo test --release --locked -p strip-meter --lib active_strip_cost -- --ignored --nocapture --test-threads=1
```

At 48 kHz with 480-frame stereo blocks, a strip took **0.912 µs** per
block for the ordinary meter and **14.121 µs** with loudness and true peak
enabled, an additional 13.209 µs per 10 ms of audio. These are medians
of nine batches of 2,000 blocks after 500 warm-up blocks. Each iteration
runs the processor and reads the controller. Input generation and setup
are excluded. Another build was active during the reserved measurement.

This measures the processor. The optional mixer panel uses the existing
live tap and analyses up to three seconds on a separate thread. Its
analysis and drawing costs are outside the figures above.

## Arrangement with 500 tracks and two open effects (2026-12-30, #1102)

```sh
cargo test --release --locked -p timeline-view-model -p arrangement-canvas --lib fifty_thousand
cargo build --release --locked -p session-app
target/release/session --null --null-block 256 /path/to/Scroll.session
```

The count tests put 100 five-second items six seconds apart on each track.
At 19 visible rows the painter examines 1,900, 190 and 19 runs for 600,
59 and 1 second views, respectively. The first marquee builds the index.
A repeat over three ungrouped items examines three intervals (previously
50,000). Moving one item between tracks changes one ID and rebuilds 200
intervals on two rows. Group expansion and folded folders can cost more.

For the desktop run generate 500 numbered tracks with 100 four-second
items each, starting at 64 × item number + 4 × (track number modulo 16)
seconds, both numbers zero-based. Share one stereo wave. Put an EQ on
the first track and a compressor on the second. Pin the EQ, open both
windows, hide the mixer and play. On an isolated 5120 × 1440 Linux desktop
at 240 Hz, scroll ten wheel steps down then ten up four times over the
track list at 50 ms spacing. Repeat over the lanes holding Ctrl for zoom.
Measure intervals between consecutive Vulkan submissions during each pass.

| Playback | Intervals | Median | p95 | Max |
| --- | ---: | ---: | ---: | ---: |
| Still | 1,287 | 2.02 ms | 5.02 ms | 10.8 ms |
| Scroll | 1,281 | 4.05 ms | 8.19 ms | 12.6 ms |
| Zoom | 2,122 | 2.10 ms | 5.97 ms | 12.9 ms |

Both effects stayed open. The 48 kHz null device reported zero late
blocks and zero dropouts. Submission intervals do not measure display
scanout. First project frame took 5.980 s, above the one-second goal (#994).

## Sixteen copies of a song over a bad network (2026-12-30, #1055)

Battleship, a debug build at idle priority, with other builds running. The
network loses one message in ten, repeats one in ten and takes 5 to 400 ms;
once a minute another copy leaves for half a minute, and works on. An hour of
the session's own clock.

| What | Number | Command |
| --- | ---: | --- |
| Took | 39 min | `just soak-sync` |
| Edits, all in every copy at the end | 14,400 | the same |
| Tracks at the end | 2,751 | the same |
| Messages lost | 89,033 | the same |

## Modulation routes at an effect's slot (2026-12-30, #1124)

What a frame costs at a slot with one automated parameter, on a Ryzen 9
9950X3D with other builds running. An effect without routes pays only the
first row.

| Routes | ns a frame |
| --- | ---: |
| None | 13.7 |
| One | 65.3 |
| Sixteen (the most a block takes) | 339.2 |

`cargo test --release -p effect-slot --lib -- --ignored --nocapture what_a_route_costs`

## A three-song set, first frame to clean stop (2026-12-31, #1037)

Three made-up songs of three streamed tones each, with a vamp, two hand-overs,
two queued jumps and a stop: 78 seconds, rendered twice (with the click and
without). A debug build on a ten-core M4 Mac mini that was building at the
same time.

| What | Number |
| --- | ---: |
| The set made, held ready and rendered once | 0.97 s (0.87 to 1.2) |
| The slowest hand-over: 20 ms of sound around it | 0.75 ms (0.69 to 1.4) |
| Memory the three songs hold | 1,814,400 bytes |

`cargo test --lib -p studio-engine -- --nocapture three_songs`

Rendered offline, so nothing here says what a sound card's callback allows, or
that a hand-over allocates nothing on it (#1043).

## A few tracks of a large song rendered (2027-01-01, #2964)

`listen.render_points` of a made-up song: 150 tracks in folders (171 with the
folders and returns), 9,000 items, 622 effects, 4 minutes, a recording of its
own on each track. Every point used to play the whole song, however few were
asked for. Now only the tracks they hear are copied and played. In a virtual
machine of 24 threads, other builds paused, but for the three late ones of
"before", which may have shared it.

| Points, seconds, from | Before | Now |
| --- | ---: | ---: |
| 1, 5 s, 10 s in | 110.6 s | 1.1 s |
| 5, 5 s, 10 s in | 77.1 s | 3.0 s |
| 20, 5 s, 10 s in | 56.3 s | 5.9 s |
| 1, 12 s, 10 s in | not measured | 1.3 s |
| 5, 12 s, 10 s in | not measured | 3.1 s |
| 20, 12 s, 10 s in | not measured | 12.4 s |
| 1, 5 s, 30 s before the end | 35.9 s | 2.9 s |
| 5, 5 s, 30 s before the end | 69.8 s | 2.4 s |
| 20, 5 s, 30 s before the end | 32.3 s | 14.4 s |
| 1, 12 s, 30 s before the end | not measured | 2.1 s |
| 5, 12 s, 30 s before the end | not measured | 3.0 s |
| 20, 12 s, 30 s before the end | not measured | 7.1 s |

One run of each, in this order: the first rows of a run also read recordings
the later ones find in memory, and two runs of twenty points differ by more
than their length says. Wherever both were measured, the files' bytes are the same.
`render_copies::a_few_points_of_a_large_song_are_a_few_tracks_work` counts the
effects made, so a whole song played again for one point fails it.

`cargo bench --profile release-fast -p studio-engine --bench short_renders -- --only early` (and `late`)

## Does a render disturb what plays? (2027-01-02, #2969)

The `short_renders` bench again, with the song playing through the engine's own
callback at its real pace, for a device that isn't there (512 frames at 48 kHz:
10.7 ms a block), and a stand-in for another device that is sent the sound and
notes the longest time without any. The Mac Pro VM (24 threads), other builds
on it paused. "Before" is without the renders' own threads giving way (nice 10).

A block is missed when it's ready after the device needed it. Each run first
plays alone, then during the work.

| Song, work | Real-time priority, cores | Missed alone | Missed during, before | Missed during, now |
| --- | --- | ---: | ---: | ---: |
| 40 tracks, the whole song exported | yes, 4 | 0 of 1,876 | 0 of 3,930 | 0 of 3,516 |
| the same | no, 4 | 0 of 1,875 | 3 of 2,960 | 0 of 2,938 |
| the same again | no, 4 | 0 of 1,875 (before: 119) | 0 of 2,737 | 0 of 2,479 |
| 150 tracks, the whole song exported | yes, 24 | 2 of 1,875 (before: 1,334) | not measured | 11 of 9,932 |
| 150 tracks of 240 s, 1 to 20 points rendered, six renders | yes, 24 | 0 of 1,876 (before: 65) | 0 in four, 34 and 74 in two | 0 in five, 62 in one |

The other device went at most 13 ms without sound wherever at most 11 blocks
were missed, and never missed a frame in any run.

What this says and doesn't:

- **A render doesn't measurably disturb playback here**, before or now: while
  the song plays it uses one thread (#2288). Giving way is for a computer with
  no core to spare, and made no difference that these runs can prove.
- This VM stalls by itself for 40 to 190 ms, with or without a render; the
  large counts above are those stalls, each a single one or a few. A first pair
  of four-core runs, made while other builds were winding down, is left out:
  42 and 62 missed alone, 614 (before) and 15 (now) during.
- Exporting 30 s of the large song while it plays took 53 s.
- Not measured: a real phone over a real network, a real sound card, and macOS,
  where the work's threads give way by quality of service instead.

`cargo bench --profile release-fast -p studio-engine --bench short_renders -- --playing --tracks 40 --items 10 --processors 1 --song 30 --only export`
under `taskset -c 0-3`, and with `--tracks 150 --items 60 --processors 1 --song 240 --only late`.
