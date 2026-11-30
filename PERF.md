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
