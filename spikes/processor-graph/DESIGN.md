# The processor graph with typed ports: what the spike decided

The plan (`proposals/studio/README.md`, weakness 2 and idea 3) says: `processor` is the real-time contract, `audio`, `midi`, `dmx` and `video` are separate contracts for what flows through a port, and `graph-engine` runs `dyn` processors in order, times each one and compensates delay. Nobody had built it. This spike builds it small and tests every claim.

**Verdict: the plan's design holds, with four corrections** (listed under "What the plan should change"). The biggest: the graph's changes can't cross to the real-time thread as a `#[value]`. Processors carry state, so they have to *move* across, not be copied. The second biggest: "one virtual call per processor per block" isn't literally true. The real cost is one `dyn` call per processor, plus one indirect call per port and per connection. That comes to about 110 ns per processor per block at 64 frames, measured below.

```sh
cd spikes/processor-graph
cargo test --workspace                         # 87 tests, about 3 s once built
cargo clippy --workspace --all-targets -- -D warnings
cargo xtask layout                             # 16 crates, budget recorded
cargo bench -p graph-assembly                  # the overhead benchmark
```

## The crates

| Crate | Kind | Folder | What it is |
|---|---|---|---|
| `time` | contract | `foundation/time` | `SampleRate`, `Block` (start, frames, rate), `offset_of`, budget |
| `processor` | contract | `foundation/processor` | the `Processor` trait, `Media`, `Kind`, `Port`, `PortBuffer`, `DelayLine`, `Inputs`/`Outputs`, `ConnectError`, `Events<E>`/`EventDelay<E>`, `Rig` and `conformance` |
| `audio` | contract | `foundation/audio` | `Audio`, `AudioBuffer` (channels × max frames); merge sums; delay is a ring per channel |
| `midi` | contract | `foundation/midi` | `Midi`, `MidiEvent { offset, bytes }` |
| `dmx` | contract | `foundation/dmx` | `Dmx`, `DmxEvent { offset, universe, channel, level }`, `Universe` |
| `video` | contract | `foundation/video` | `Video`, `FrameEvent { offset, frame: FrameHandle }`; one source per input |
| `graph-engine` | impl | `features/engine/graph/graph-engine` | `graph()`, `GraphController`, `GraphProcessor`, `GraphError`, `Outlet<M>`, `metric` |
| `gain`, `fixed-delay`, `ducker`, `click-voice`, `legato-voice`, `cue-player`, `frame-pass` | impl | `features/<area>/<feature>/` | toy processors: audio, audio with latency, a sidechain, MIDI→audio, MIDI→audio with lookahead, MIDI/time/sound→DMX (ports of three kinds), video with latency |
| `graph-assembly` | assembly | `apps/graph-assembly` | test-only: the all-media graph (`tests/common`), the tests, the benchmark |

Line counts, from `python3 proposals/studio/count.py spikes/processor-graph`: 1,445 lines of code and 1,455 of tests, 86 test functions. The contracts are 613 lines of code, `graph-engine` 528, and the seven toys 288 together.

## The contract, as decided

```rust
// processor
pub trait Media: Sized + 'static {
    const NAME: &'static str;          // "audio"
    const FAN_IN: bool;                // may several outputs feed one input?
    type Buffer: Send + 'static;       // one port, one block, allocated up front
    type Delay: Send + 'static;        // a fixed delay of this media
    fn buffer(format: &Format) -> Self::Buffer;                          // control side
    fn clear(buffer: &mut Self::Buffer, frames: u32);                    // real-time
    fn merge(into: &mut Self::Buffer, from: &Self::Buffer, frames: u32); // real-time
    fn delay_line(frames: u32, format: &Format) -> Self::Delay;          // control side
    fn delay(line: &mut Self::Delay, buffer: &mut Self::Buffer, frames: u32); // real-time
}

pub trait Processor: Send {
    fn name(&self) -> &'static str;
    fn ports(&self) -> &[Port];        // read once, when added
    fn latency(&self) -> u32 { 0 }     // read once, when added
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>);
}

pub struct Port { pub name: &'static str, pub direction: Direction, pub kind: Kind }
Port::input::<Audio>("in")             // const fn: `const PORTS: &[Port] = &[..]`
inputs.get::<Audio>(0) -> Option<&AudioBuffer>
outputs.get_mut::<Dmx>(0) -> Option<&mut Events<DmxEvent>>

pub struct Format { pub max_frames: u32, pub channels: u16, pub events: u32 }
```

The errors raised when the graph is built are values, found on the control side, and leave the graph as it was:

```rust
// processor: the rule, a pure function (Port::can_feed)
pub enum ConnectError { KindMismatch { from, to }, NotAnOutput(name), NotAnInput(name) }
// graph-engine
pub enum GraphError {
    UnknownNode(NodeId), UnknownPort { node, port, direction }, Connect(ConnectError),
    FanIn { media }, Loop, AlreadyConnected, NotConnected, Full { capacity }, Busy { pending },
}
// a block longer than Format::max_frames, from GraphProcessor::process
pub struct TooLong { frames, max }
```

## Decisions, each with its reason and what was rejected

**1. How media kinds stay open.** `processor` defines the `Media` trait, and `Kind::of::<M>()` (a `const fn`) captures one media's functions as a small table of fn pointers, along with its `TypeId`. A `PortBuffer` is a `Box<dyn Any + Send>` plus its `Kind`. The graph clears, merges and delays buffers through the `Kind` and never names a media type. A new kind is a new crate implementing `Media`, with no edit to `processor` or `graph-engine` (DMX and video were added that way here). The price is that the set of *operations* is closed: a fifth thing the graph does to every media (say, crossfading) is an edit to `processor`.
- *Rejected: an enum of kinds in `processor`.* It's closed, so every new kind would edit the most-depended-on contract.
- *Rejected: `dyn Any` with the graph registering kinds by `TypeId`.* An unregistered kind would compile and then fail at run time, which is weakness 3 again. With the table in the port declaration, nothing needs registering.
- *Rejected: ports as static tuples (`type Inputs = (Audio, Midi)`).* This rules out run-time port counts (a mixer with N inputs) and pushes generics into the graph.
- *Rejected: unchecked pointer casts.* Contracts are `forbid(unsafe_code)`, and a checked downcast measures cheap enough.

**2. No downcast failure at run time.** The graph builds every buffer from the processor's own declared ports, and connects only equal kinds (`Port::can_feed`). So the graph's own downcasts always succeed. If one ever didn't, the call does nothing; it never panics. A processor's own `inputs.get::<M>(i)` returns `None` only if it asks for something it didn't declare, and its own tests and `processor::conformance` catch that.

**3. The per-block path.** For each processor in order:
- clear its inputs and outputs;
- merge each connection into its input, through the connection's delay if it has one;
- make one `dyn` call to `process`, timed.

Each clear and merge is one fn-pointer call plus a `TypeId` check. Nothing allocates. Each input and output is owned by its processor's node, and a connection *copies* (sums or merges) into the input. That keeps borrowing simple and safe. It also gives fan-in, sends and compensation one mechanism.
- *Rejected for now: letting an input read the upstream output buffer in place.* That's zero-copy, but it needs a buffer-lifetime allocator or `unsafe`. It is the first optimisation to make if the numbers below matter.

**4. Changes cross as one boxed value in a queue, and come back to be freed.** `commit()` compiles a `Box<Update>` holding:
- the new nodes (each processor with its buffers);
- the slots of the removed nodes;
- the new schedule (order, links, delay lines).

The real-time side takes it at the start of a block. It swaps everything in and pushes the same box back on a second `rtrb` queue, now holding the old schedule and the removed processors. The controller drops it in `collect()`, which `commit()` calls first; an app also calls it on a timer. At most `CHANGES_IN_FLIGHT` (8) changes can be waiting, so the queue back can never be full. A ninth is refused with `GraphError::Busy`.
- *Rejected: the schedule as a `#[value]` (a triple buffer).* A triple buffer needs `Clone` and keeps three copies, and processors have state (a reverb's tail, a delay's ring), so they must move. Separating "processors by command, schedule by value" was also rejected: the two could arrive in different blocks, leaving a schedule that names a slot whose processor hasn't arrived. One queue makes every change atomic at a block boundary.

**5. Delay compensation is per connection, worked out at commit** (`compile::plan`, pure, unit-tested). A processor's inputs arrive when the latest of them does, and every earlier connection into it is delayed by the difference. That includes sidechains. **Every outlet is then aligned to the latest outlet, whatever its media**, so audio, MIDI, DMX and video leave the graph together. The old engine does the same per connection, but for audio only (see the survey below). When the graph is edited, a delayed connection that is unchanged in both ends and length hands its delay line to the new schedule, so sound already in flight survives the edit (`editing_the_graph_while_sound_is_in_flight_keeps_it`).

**6. What compensation means for each media.** There is one clock for everything: frames at the engine rate, and every event carries an offset in frames. Delaying events moves each one later by *d* frames, into a later block if it has to (`EventDelay`, with bounded storage; overflow is dropped and counted). For MIDI and DMX that keeps them sample-accurate. For video, the same handle is shown *d* frames later. Whoever owns the frame pool must keep a frame alive for the graph's latency. That last part is unbuilt; `video`'s docs say so.

**7. Rules for fan-in.**
- **Audio sums.**
- **MIDI merges** in time order; events on one frame keep the order the connections were made in.
- **DMX** merges by the same rule. Applied to a `Universe` in order, that means latest takes precedence, and on a tie the last connected source wins. The old engine merges lighting in *attribute space* (dimmers highest-takes-precedence, everything else latest-takes-precedence, with playback priority classes) before any DMX exists. That stays the lighting player's job; raw DMX only needs one rule that is predictable.
- **Video refuses a second source** (`FAN_IN = false`), as a build-time `GraphError::FanIn`. A compositor declares two inputs instead.

**8. Loops are refused when connecting** (`GraphError::Loop`). The old engine drops a feedback edge silently. Feedback with a one-block delay isn't supported (see "Still unproven").

**9. Sends and sidechains need no special case.** A send is fan-out from the chosen tap point into a gain processor (its level), then fan-in to the bus. Pre-fader or post-fader is only where the tap is. A sidechain is a second input port, compensated like any other. The old engine special-cases both.

**10. Parameters reach the processor as a `#[value]`.** The gain uses `#[architect::processor]` with `#[value] level` and glides in a straight line across one block (`a_new_level_is_reached_in_a_straight_line…`, `a_fader_s_level_reaches_its_processor_as_a_value`).
- *Not chosen yet: automation as events with offsets.* It fits this design better than expected. Automation can be a `control` media kind: events of (offset, parameter, value) on a port, sample-accurate, merged and delay-compensated by the graph for free. The old engine compensates neither MIDI nor automation. Recommended as the next contract, and it needs no change to `processor` or the graph.

**11. Metering.** Every node gets its own `architect::rt::block_meter(processor.name())`, recorded around its one `process` call, with its declared latency set once. The whole graph, and the lateness reported by `woke_late`, are two more meters. `GraphController::meters()` returns them in run order as `NodeMeter { node: Option<NodeId>, meter }`. Names repeat (two `gain`s), so the `NodeId` tells them apart. `report()` emits one event per meter with every number, using the names in `graph_engine::metric` (`metric::ALL`), the same names as daw-lite's telemetry list.
- *Not reused: `rt::Meters`.* Its `add` takes a static `Metered` type, and here processors are `dyn`.

**12. A block longer than `Format::max_frames` is refused with `TooLong`**, not clamped or split, because outlets are read after `process`. A device loop sets `max_frames` from the device.

## Numbers

### The benchmark: the graph's own cost per processor per block

`cd spikes/processor-graph && cargo bench -p graph-assembly`. Machine: AMD Ryzen 9 9950X3D, Linux 6.18.65, rustc 1.99.1, 2026-11-30. Other builds were running (load average about 18 on 32 threads). Stereo, chains of processors that do nothing but look up their two ports.

| Frames | Processors | Through the graph (median) | Fixed chain by hand (median) | Overhead per processor per block |
|---|---|---|---|---|
| 64 | 10 | 1.191 µs | 49.5 ns | **114 ns** |
| 64 | 100 | 11.32 µs | 500.7 ns | **108 ns** |
| 64 | 1,000 | 117.0 µs | 4.828 µs | **112 ns** |
| 512 | 10 | 2.253 µs | 50.75 ns | **220 ns** |
| 512 | 100 | 24.21 µs | 510.7 ns | **237 ns** |
| 512 | 1,000 | 251.2 µs | 4.924 µs | **246 ns** |
| | `clock_twice` (timing one processor) | 41.97 ns | | |

What the numbers say:
- **The overhead is linear in processors, about 110 ns each at 64 frames.** 42 ns of that is the two clock reads that time each processor, which the plan requires. The rest is about 45 ns of fixed indirection plus about 0.3 ns per frame of clearing and copying stereo buffers. At 512 frames that copying is the larger part.
- **As a share of the deadline:** 100 processors at 64 frames take 11 µs of a 1,333 µs block (0.85%). 1,000 at 512 frames take 251 µs of 10,667 µs (2.4%). 1,000 at 64 frames take 117 µs of 1,333 µs (8.8%). That last case is where in-place buffers (decision 3) would pay.
- **The hand-written chain** costs 5 ns per processor: the two port lookups, with static dispatch and no copying.

The bound that keeps it true is `tests/overhead.rs`: 100 processors, 64 frames, 2,000 blocks, in an unoptimised test build, must cost under 20 µs per processor per block. Measured in that build: 2.715 µs.

### Tests

`cargo test --workspace` exits 0: 87 passed (86 test functions plus one doc-test), about 3 s once built. The longest test is the no-allocation test, at 1.6 s. Nothing sleeps, and nothing uses a device or the network.

| What the brief asked for | Test |
|---|---|
| 1. Typed ports are refused when the graph is built | `graph-engine/tests/controller.rs`: `audio_into_a_dmx_port_is_refused_when_the_graph_is_built`, `a_second_video_source_into_one_input_is_refused`, `a_loop_is_refused`, `unknown_ports_nodes_and_repeats_are_refused`, `a_refused_change_leaves_the_graph_as_it_was`; the rule itself in `processor` (`a_connection_between_kinds_is_refused`, …) |
| 2. A graph, not a chain | `graph-assembly/tests/graph.rs`: `every_media_kind_runs_in_one_graph_on_one_clock` (fan-out, audio fan-in, MIDI merge, a send, a sidechain, all four kinds), `rerouting_a_send_takes_effect_at_the_next_block`, `editing_the_graph_while_sound_is_in_flight_keeps_it`; order in `compile::tests` |
| 3. Latency and compensation | `latency.rs`: `an_impulse_through_two_paths_of_different_latency_arrives_once_to_the_sample` (frame 814 = 777 + 37, value 2.0), `midi_dmx_and_video_are_held_back_with_the_audio` (250 frames, more than three blocks), `every_toy_processor_s_measured_latency_is_its_declared_latency`, `a_block_is_any_length_up_to_the_longest`; each toy measures itself too (`fixed-delay` for 0, 1, 63, 64, 100 and 300 frames; `frame-pass`) |
| 4. Sample-accurate events | `a_cue_lands_on_the_exact_frame_inside_its_block` (written at 1,000, out at block 17 offset 12 after 100 frames of compensation); `cue-player`'s `a_cue_at_a_position_lands_on_that_frame…`; the clicks and cues for each note land on the same frame |
| 5. Every processor metered | `meters.rs`: one meter per processor, named by it; each counts every block and knows its declared latency; wake-up lateness against the block's length; the report uses `metric::ALL` |
| 6. No allocation while reconfigured | `graph-assembly/tests/no_alloc.rs`: the whole graph under `rt::assert_no_alloc` for at least 20,000 blocks and at least 300 changes taken in. Meanwhile another thread adds and removes a gain, moves a send between the bus and the master, sets a fader and changes the show. Every toy also has its own `no_alloc.rs` |
| 7. Benchmark and bound | `benches/overhead.rs`, `tests/overhead.rs` |
| 8. Parameters | `gain`'s tests and `a_fader_s_level_reaches_its_processor_as_a_value` |

### Each check, seen to fail once

Each was broken on purpose with `scripts/break-one.sh <file> <old> <new> <cargo test args>` (replace one line, run the guarding test, restore from git):

| Broken | Test that failed | How |
|---|---|---|
| `Port::can_feed` skips the kind check | `audio_into_a_dmx_port_is_refused…` | `left: Ok(())`, `right: Err(Connect(KindMismatch { from: "audio", to: "dmx" }))` |
| every compensation delay set to 0 | `an_impulse_through_two_paths…` | `[(777, 1.0), (814, 1.0)]` instead of `[(814, 2.0)]` |
| delay lines not carried over on an edit | `editing_the_graph_while_sound_is_in_flight_keeps_it` | 1.0 instead of 1.75 at frame 1,100: the kick in flight was lost and the snare wasn't ducked |
| the real-time side drops replaced changes itself | `no_alloc` | "this thread allocated or freed 329 time(s)". The first time, this **hung** instead of failing: the editor thread waited forever for a real-time side that had panicked. Fixed with a drop guard and an editor that stops waiting once the test is over (second commit) |
| one allocation per processor per block | `no_alloc` | "allocated or freed 705704 time(s)" |
| processors not timed | `each_meter_counts_every_block…` | `impulses: left 0, right 100` |
| video takes several sources | `a_second_video_source…` | `Ok(())` instead of `FanIn { media: "video" }` |
| the gain ignores its `#[value]` | `a_fader_s_level_reaches…` | 1.75 instead of 1.25 |
| events past the block end are lost | `midi_dmx_and_video_are_held_back…` | DMX `[]` instead of `[(1250, 4, 200)]` |
| overhead bound tightened to 1 ns | `the_graph_costs_little…` | "2.715µs per processor per block" |
| the legato voice declares latency 0 (but still plays its attack 480 frames late) | `a_voice_that_looks_ahead_starts_10_ms_early…` | `[(2000, 1.25), (2480, 1.0)]` instead of `[(2000, 0.25), (2480, 2.0)]`: the click wasn't held back, so it sounded with the prefire, not the attack |
| the sound trigger fires on every loud frame | `sound_fires_its_cue_on_the_frame_it_gets_loud…` | `[70, 71, …, 135, 200]` instead of `[70, 200]` |
| the kick not connected to the cue player's `sound` | `every_media_kind_runs_in_one_graph_on_one_clock` | the channel-3 cue at 1,100 missing |

While breaking the last three, `break-one.sh` restored two files from the last commit, which didn't have the new work yet. The work was re-applied from the same edits, and the script now refuses a file that is untracked or has uncommitted changes (seen to refuse).

Layout: `cargo xtask layout` reports "16 crates, every dependency edge allowed, nothing recompiles more than recorded". Adding `legato-voice`, and audio to `cue-player`, made it fail (audio 4→6, midi 2→3, processor 12→13, time 13→14). It was re-recorded on purpose, with the reason in the commit.

## Three findings from the parity inventory

### 1. Lookahead (the sampler's orchestral legato)

**Decided: a processor declares its lookahead as its latency. There is nothing new in the contract.** Today's legato prefire reads coming notes from a `TrackDocument` (`PlayMode::Lookahead`). A processor that only sees its block can't do that, and it doesn't need to:
- The voice says `latency() = lookahead`, so the graph holds every parallel path back by that much.
- When it hears a note at frame *t*, it starts the prefire at output frame *t* and plays the attack *lookahead* frames later.
- After compensation the attack lands where every other path plays that note, and the prefire starts *lookahead* early. Seen from the music, the voice started before the note it was told about.

It works for any source (an item on the timeline, another processor, a keyboard), and compensation already does the rest, including for MIDI, DMX and video.

The test is `latency.rs`, `a_voice_that_looks_ahead_starts_10_ms_early_and_lands_on_time`. The toy `legato-voice` with 480 frames (10 ms) of lookahead and a click voice both get one note at frame 2,000:
- the legato attack and the click land together on 2,480 (summed to 2.0);
- the prefire starts on 2,000, 480 frames before them;
- the graph's latency is 480.

Breaking the declaration made the click sound with the prefire instead of the attack (see the table above).

The cost, and the alternative kept for later:
- **Playback is later by the lookahead.** Fine when playing a project. A live player hears it too, but a live note can't be known early anyway, and today's code has a live mode without prefire for that case. A voice that looks ahead could switch its latency off for live input, but latency is read once when the voice is added (see "Still unproven").
- **"Read ahead" from the timeline instead of latency** was rejected for now. The item player would hand an instrument events past the end of the block, on a port marked as reading ahead, and nothing would be added to the graph's latency. But it only works for timeline sources, it puts event offsets past the block into the contract, and the graph would have to work out how far ahead each source must read. It's the right thing to add if a sampler's lookahead (hundreds of milliseconds for some legato libraries) makes playback latency unacceptable. Unproven.
- The null tests' `SIGNAL_NO_PREFIRE` maps to a lookahead of 0: no prefire, no latency (`with_no_lookahead_there_is_no_prefire`). `SIGNAL_ARRIVAL_SEMANTICS` (whether a note's time is its attack or its prefire) is decided by this design: **the note's time is its attack**, the prefire comes before it.

### 2. A cue player with an audio input

**Done.** The toy `cue-player` now has ports of three kinds: `notes` (MIDI in), `sound` (audio in) and `dmx` (DMX out), checked by `its_ports_are_of_three_kinds`.
- **The trigger.** `Trigger::Sound(threshold)` fires a cue on the first frame the sound (the loudest channel) rises above the threshold. It fires once per onset, sees an onset on the first frame of a block, and is sample-accurate (`sound_fires_its_cue_on_the_frame_it_gets_loud_and_only_then`).
- **In the all-media graph,** the kick feeds the cue player's `sound`. Its cue lands on 1,100, the same frame as the kick in the audio output after 100 frames of compensation.
- **No change was needed** in `processor` or `graph-engine`: mixed kinds were already allowed, and the audio input is compensated like any other.
- **Sound-reactive recipes** (a level that follows the band's RMS, not just a trigger) are the same port read continuously: one DMX event per block, or per sub-block, at the level's frame. Not built; it needs a lighting-side decision on smoothing and rate.

### 3. A rig (a guitar or keys chain) inside a node

**Decided: a rig is one processor that owns its own chain, in its own implementation crate (`signal/chain/signal-engine`; "rig" is now *signal*). It is not a sub-graph run by `graph-engine`.** Built: `signal-engine` wraps `signal-dsp`'s processor (today's `signal-core`), which already takes graphs, swaps and parameter changes through its own rings and cuts its blocks at every change; its ports are `in` (audio), `midi` and `out` (audio), and it declares its installed chain's latency. Why:
- **The rig splits blocks for its parameters; the graph doesn't.** Today's `signal-core` splits the host block at every parameter, macro or MIDI change (and at 1,024 frames), so changes are sample-accurate. That's a property of the chain, not the engine. Splitting the whole graph at every change of any parameter would cost every processor for one processor's needs.
- **Macros are the rig's state.** Eight macros modulating parameters across many blocks belong to the chain and its controller, not to a general graph.
- **Inside, it's all audio** (lanes of blocks, plus parallel lanes that sum). The typed ports, the media table and per-connection copying buy nothing there. A hand-written chain costs about 5 ns per block per stage against the graph's 110 ns (the benchmark).
- **It composes cleanly with the graph:**
  - Latency: the rig compensates its own parallel lanes and declares their total as its latency, so the outer graph sees one number.
  - Metering: the outer graph meters the rig as one processor. The rig times its own blocks and reports them through its controller if wanted.
  - Swapping a rig's chain: the same crossing as the graph's (a boxed change and a queue back). That's one more reason for architect to provide it (see "What architect needs").

**What it costs:** the rig re-implements ordering and compensation for its lanes. Today that's `signal-core`'s `graph.rs`, 1.8k lines. The cheap way to avoid that duplication is to move `graph-engine`'s `compile.rs` (order, compensation, loop check; 104 lines of pure functions over plain values, doc comments included) into a library crate, `graph-plan`, that both use.

**Nested graphs were considered** (a processor that runs a `GraphProcessor` inside). They would work for the parts that are static. Compensation composes if the inner graph's latency is its declared latency, and metering composes by appending the inner meters. But two things make them wrong for rigs:
- An inner edit changes the outer node's latency, and latency is read once, when the node is added.
- Nested graphs still don't split blocks at parameter changes.

The general version of that splitting is the `control` media kind recommended above: a rig takes parameter events on a port and splits its own block at their offsets.

## What today's engine does (read, not built), and what that settled

Surveyed in `studio/main/crates/studio-engine`:
- **Graph shape.** It is a graph of *tracks* (Kahn order per snapshot), always interleaved stereo. Sidechains and aux outputs go through side methods, not ports. Feedback edges are dropped silently.
- **Delay compensation** is per connection, but audio only. MIDI items and plug-in automation are not shifted. Latency is polled every block, and a changed delay crossfades over 128 frames, *reallocating on the audio thread*.
- **Graph changes** reach the audio thread as an `Arc` snapshot swapped with `try_lock`. Plug-ins sit behind an `RwLock`, and a busy one is skipped for the block (it plays dry).
- **Lighting** runs on a seconds clock fed once per audio buffer, and DMX is sent once per render frame. It is not sample-accurate. Merging happens in attribute space.
- **Meters** are per track. There are no per-plug-in meters.

This design keeps per-connection compensation and extends it to every media. It replaces the locks with one queue and a return queue, makes sidechains real ports, refuses loops instead of dropping them, and puts DMX on the audio clock.

## What the plan should change

1. **Idea 3, "one virtual call per processor per block"** should read: one `dyn` call per processor, plus one indirect call per port and per connection, about 110 ns per processor per block at 64 frames and 240 ns at 512 (this file).
2. **How the graph crosses to the real-time thread:** a boxed change in a queue, with a queue back for freeing on the control side. Not a `#[value]`. A `#[value]` is right for parameters and for a player's schedule, not for processors.
3. **`processor` is `no_std` + `alloc`**, and it holds the shared event shape (`Events<E>`, `EventDelay<E>`) that `midi`, `dmx` and `video` use. It also carries `Rig` and `conformance`, so every processor is tested the same way.
4. **Outlets are a concept**, aligned across media. "A cue lands on the frame of its downbeat" (step 9) depends on it.
5. Smaller points:
   - the plan says both `graph-engine` (idea 3) and `engine-graph` (step 1); use `graph-engine`;
   - add a `control` media kind (automation as events) to `foundation/`;
   - mark weakness 2 as "proven small" and add a new one: the graph copies buffers per connection, which is 8.8% of a 64-frame block at 1,000 processors;
   - the budget counts implementations used only as dev-dependencies of an assembly as recompiling 0 crates, so a test-only assembly makes the toys look free. The real assembly takes them as normal dependencies.
6. **Lookahead goes in the plan:** it is declared latency (this file's "Three findings"). The plan's weakness list doesn't mention it today.
7. **A rig is one processor**, owning its chain, in `signal/chain/signal-engine` (built). The parity inventory notes the plan lacked that crate. It should share the planning arithmetic with `graph-engine` through a `graph-plan` library.

## Still unproven

- **Switching lookahead off for live input.** A sampler would want to drop its prefire latency while someone plays it live. That's the same unbuilt path as a latency that changes.
- **Read-ahead from the timeline**, for lookahead too long to accept as latency (see "Three findings").
- **Latency that changes while running** (a plug-in reporting a new latency). The graph reads it once, at add. A change needs a recompile, triggered by something the processor reports (a `#[state]`), and a delay that changes length starts empty. The old engine crossfades it. Not built.
- **Channel counts per port** (mono into stereo, surround). `Format::channels` is one count for the whole graph.
- **Feedback with a one-block delay; running across several threads** (the old engine uses a pool of lanes); **in-place buffers** (decision 3).
- **Commit cost for big graphs.** `connect` checks for loops with a walk over the edges, and `commit` rebuilds every link and allocates every delay line. Fine on the control side, but not measured at 1,000 processors.
- **Hosting real plug-ins** (CLAP or VST3 behind `Processor`), the video frame pool, a real device and real-time priority, and the transport mapping clock to timeline (`Block` here is the engine clock only).
- **Events dropped** for want of room are counted in each buffer (`Events::dropped`, `EventDelay::dropped`) but not reported as a metric.
- **Freed memory waits for `collect()`.** An idle controller must call it on a timer, or replaced schedules wait until the next commit. The bound is 8 changes, so it can't grow without limit.

## What step 1 should copy into `foundation/` unchanged

The six contract crates, each its `Cargo.toml` and `src/`, with `thiserror` on the workspace's `contract-allow` list:

- `foundation/time`
- `foundation/processor` (`lib.rs`, `events.rs`, `rig.rs`)
- `foundation/audio`
- `foundation/midi`
- `foundation/dmx`
- `foundation/video`

Also, though not into `foundation/`: `features/engine/graph/graph-engine` goes to the same path. Its tests come with it: `tests/controller.rs` here, and from `graph-assembly/tests` the all-media graph, the latency, meter and no-allocation tests, and the overhead bound and benchmark. Those move into the engine's assembly. The toys are examples and are not copied.

## What architect needs

- **`BlockRecorder::set_latency` made public and documented** (`architect-changes.patch`, against `lean-0.1.0`; it applies with `patch -p1`). A host running `dyn` processors sets each one's latency once. It's `#[doc(hidden)]` today; this spike calls it anyway.
- **A queue from real-time to control for memory to free** (the guide's "basedrop" row). Every graph-like host will hand-write it with `rtrb`, as this one does, along with the in-flight bound that keeps it from filling. A `rt::give_back::<T>(capacity)` pair with that bound built in would be about 40 lines. Not done here.
- **Either an instance label on a `Meter`, or `NodeMeter` moved into architect.** `block_meter(name: &'static str)` names a kind, not an instance.
- Every `#[architect::processor]` struct carries its own stopwatch. When a graph times it from outside, that stopwatch sits unused (an `Arc` per processor). It's harmless, but worth knowing.
