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
| `studio-engine` (the assembly) | studio-engine, engine | 0.27 s | the same, on `apps/studio-engine/src/lib.rs` |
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
bound that keeps it true is `apps/studio-engine/tests/graph/overhead.rs`.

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
| Engine start: `main` to listening (telemetry, graph, device, socket) | 0.74 to 0.85 ms (one start of five 1.96 ms) | `histogram.engine_start_ms` on the `engine listening` line |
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
