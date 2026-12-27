//! The graph split in two: the steps rendered ahead run by the ahead pass
//! (in blocks of its own, the guard's), the live ones by the real-time
//! side reading the lanes; and what comes out is what the graph run whole
//! plays, bit for bit, through delay-compensated paths, stateful
//! processors, a substitute's output and a hand-over each way.

use audio::Audio;
use dmx::Dmx;
use processor::{Format, Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};

use crate::{AheadPass, GraphController, GraphProcessor, LaneSource, graph};

const FRAMES: u32 = 64;
const RATE: SampleRate = SampleRate::constant(48_000);

fn format(guard: u32) -> Format {
    Format {
        max_frames: FRAMES * guard,
        channels: 2,
        events: 8,
    }
}

/// A source with memory: each frame from its own count.
struct Tone {
    n: u64,
    step: u64,
}

impl Processor for Tone {
    fn name(&self) -> &'static str {
        "tone"
    }
    fn ports(&self) -> &[Port] {
        const PORTS: &[Port] = &[Port::output::<Audio>("out")];
        PORTS
    }
    fn process(&mut self, block: &Block, _: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let Some(out) = outputs.get_mut::<Audio>(0) else { return };
        for k in 0..block.frames as usize {
            let v = ((self.n * self.step) % 97) as f32 / 97.0 - 0.5;
            self.n += 1;
            out.channel_mut(0)[k] = v;
            out.channel_mut(1)[k] = -v * 0.5;
        }
    }
}

/// The clock: the block's own frames, as sound (what the ahead pass must
/// be handed in its place).
struct Clock;

impl Processor for Clock {
    fn name(&self) -> &'static str {
        "clock"
    }
    fn ports(&self) -> &[Port] {
        const PORTS: &[Port] = &[Port::output::<Audio>("out")];
        PORTS
    }
    fn process(&mut self, block: &Block, _: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let Some(out) = outputs.get_mut::<Audio>(0) else { return };
        clock(block, out);
    }
}

fn clock(block: &Block, out: &mut audio::AudioBuffer) {
    for k in 0..block.frames as usize {
        let v = ((block.start + k as u64) % 1_000) as f32 / 1_000.0;
        out.channel_mut(0)[k] = v;
        out.channel_mut(1)[k] = v;
    }
}

/// A one-pole smear (state across blocks); with a latency, its output that
/// many frames late.
struct Smear {
    state: [f32; 2],
    latency: u32,
    line: Vec<[f32; 2]>,
    at: usize,
}

impl Smear {
    fn new(latency: u32) -> Smear {
        Smear {
            state: [0.0; 2],
            latency,
            line: vec![[0.0; 2]; latency as usize + 1],
            at: 0,
        }
    }
}

impl Processor for Smear {
    fn name(&self) -> &'static str {
        "smear"
    }
    fn ports(&self) -> &[Port] {
        const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];
        PORTS
    }
    fn latency(&self) -> u32 {
        self.latency
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        for k in 0..block.frames as usize {
            for c in 0..2 {
                self.state[c] += 0.1 * (input.channel(c)[k] - self.state[c]);
            }
            self.line[self.at] = self.state;
            let len = self.line.len();
            let late = self.line[(self.at + 1) % len];
            self.at = (self.at + 1) % len;
            out.channel_mut(0)[k] = late[0];
            out.channel_mut(1)[k] = late[1];
        }
    }
}

/// Sound in, the same out: a bus, the master.
struct Through;

impl Processor for Through {
    fn name(&self) -> &'static str {
        "through"
    }
    fn ports(&self) -> &[Port] {
        const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];
        PORTS
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        for c in 0..2 {
            out.channel_mut(c)[..block.frames as usize].copy_from_slice(&input.channel(c)[..block.frames as usize]);
        }
    }
}

struct Made {
    controller: GraphController,
    processor: GraphProcessor,
    outlet: graph::NodeId,
}

/// The song: three tracks rendered ahead (one smeared, one latent so its
/// neighbours are delayed to match, one following the clock) and one live
/// track, into a live bus and master, out.
fn song(guard: u32, workers: usize) -> Made {
    let (mut g, processor) = crate::graph_with_workers(format(guard), 32, workers);
    let clock = g.add(Clock).unwrap();
    let follow = g.add(Smear::new(0)).unwrap();
    let a = g.add(Tone { n: 0, step: 7 }).unwrap();
    let a_fx = g.add(Smear::new(0)).unwrap();
    let b = g.add(Tone { n: 0, step: 13 }).unwrap();
    let b_fx = g.add(Smear::new(37)).unwrap();
    let live = g.add(Tone { n: 0, step: 29 }).unwrap();
    let bus = g.add(Through).unwrap();
    let master = g.add(Smear::new(0)).unwrap();
    let outlet = g.add_outlet::<Audio>().unwrap();
    for (from, to) in [
        (clock, follow),
        (follow, master),
        (a, a_fx),
        (a_fx, bus),
        (b, b_fx),
        (b_fx, bus),
        (live, bus),
        (bus, master),
        (master, outlet),
    ] {
        g.connect(from, "out", to, "in").unwrap();
    }
    for node in [follow, a, a_fx, b, b_fx] {
        g.set_ahead(node, true).unwrap();
    }
    g.set_substitute(clock).unwrap();
    g.commit().unwrap();
    Made {
        controller: g,
        processor,
        outlet,
    }
}

/// `blocks` device blocks, the graph run whole.
fn whole(blocks: usize) -> Vec<f32> {
    let mut m = song(1, 0);
    let mut out = Vec::new();
    for b in 0..blocks {
        let block = Block::new(b as u64 * u64::from(FRAMES), FRAMES, RATE);
        m.processor.process(&block).unwrap();
        take(&m, &mut out);
    }
    out
}

fn take(m: &Made, out: &mut Vec<f32>) {
    let buffer = m.processor.output::<Audio>(m.outlet, 0).unwrap();
    for k in 0..FRAMES as usize {
        out.extend([buffer.channel(0)[k], buffer.channel(1)[k]]);
    }
}

/// Lanes rendered ahead over a guard block, read a device block at a time.
struct Rendered {
    lanes: Vec<Vec<f32>>,
    from: usize,
}

impl LaneSource for Rendered {
    fn lane(&self, lane: usize) -> Option<&[f32]> {
        let lane = self.lanes.get(lane)?;
        lane.get(self.from * 2..(self.from + FRAMES as usize) * 2)
    }
}

/// One guard block rendered ahead from device frame `start`.
fn render_ahead(pass: &mut AheadPass, start: u64, guard: u32) -> Rendered {
    assert!(pass.begin(), "the ahead pass holds its steps");
    let frames = FRAMES * guard;
    pass.process(&Block::new(start, frames, RATE), &mut |_, _, buffer| {
        clock(&Block::new(start, frames, RATE), buffer.get_mut::<Audio>().unwrap());
    });
    let lanes = (0..pass.lanes())
        .map(|n| {
            let lane = pass.lane(n).unwrap();
            (0..frames as usize)
                .flat_map(|k| [lane.channel(0)[k], lane.channel(1)[k]])
                .collect()
        })
        .collect();
    pass.end();
    Rendered { lanes, from: 0 }
}

/// The same blocks split: the first whole, the rest with the ahead steps
/// rendered a guard block at a time; `whole_at` are guard blocks the
/// real-time side takes back and plays whole, handing over again after.
fn split(blocks: usize, guard: u32, workers: usize, whole_at: &[usize]) -> Vec<f32> {
    let mut m = song(guard, workers);
    let mut pass = m.processor.ahead_pass(workers);
    assert!(pass.pool.is_none(), "no workers of its own until it renders");
    let mut out = Vec::new();
    m.processor.process(&Block::new(0, FRAMES, RATE)).unwrap();
    take(&m, &mut out);
    let mut b = 1;
    let mut group = 0;
    while b < blocks {
        let start = b as u64 * u64::from(FRAMES);
        if whole_at.contains(&group) {
            assert!(m.processor.take_back(), "nothing rendering: back at once");
            for _ in 0..guard {
                m.processor
                    .process(&Block::new(b as u64 * u64::from(FRAMES), FRAMES, RATE))
                    .unwrap();
                take(&m, &mut out);
                b += 1;
            }
        } else {
            assert!(m.processor.hand_over());
            let mut rendered = render_ahead(&mut pass, start, guard);
            for k in 0..guard as usize {
                rendered.from = k * FRAMES as usize;
                m.processor
                    .process_live(&Block::new(b as u64 * u64::from(FRAMES), FRAMES, RATE), &rendered)
                    .unwrap();
                take(&m, &mut out);
                b += 1;
            }
        }
        group += 1;
    }
    // Every split here renders ahead at least once.
    assert_eq!(pass.pool.is_some(), workers > 0, "its workers made once it rendered with any");
    out.truncate(blocks * FRAMES as usize * 2);
    out
}

fn first_difference(a: &[f32], b: &[f32]) -> Option<(usize, f32, f32)> {
    a.iter()
        .zip(b)
        .position(|(x, y)| x.to_bits() != y.to_bits())
        .map(|i| (i / 2, a[i], b[i]))
}

#[test]
fn split_at_the_device_block_plays_what_whole_plays_bit_for_bit() {
    let blocks = 41;
    let (a, b) = (whole(blocks), split(blocks, 1, 0, &[]));
    assert!(a.iter().any(|s| s.abs() > 0.01), "the song sounds");
    assert_eq!(first_difference(&a, &b), None);
}

#[test]
fn the_guard_renders_in_blocks_of_its_own_and_plays_the_same() {
    // A guard block four device blocks long (256 against 64): the steps
    // rendered ahead never see a device block.
    let blocks = 41;
    assert_eq!(first_difference(&whole(blocks), &split(blocks, 4, 0, &[])), None);
}

#[test]
fn taken_back_and_handed_over_again_the_song_plays_on_unchanged() {
    let blocks = 65;
    assert_eq!(first_difference(&whole(blocks), &split(blocks, 4, 0, &[3, 4, 9])), None);
}

#[test]
fn the_live_steps_run_on_the_workers_the_same() {
    let blocks = 33;
    assert_eq!(first_difference(&whole(blocks), &split(blocks, 2, 3, &[5])), None);
}

#[test]
fn a_hand_over_waits_for_changes_to_be_taken_in() {
    let mut m = song(1, 0);
    assert!(!m.processor.hand_over(), "the first commit isn't taken in yet");
    m.processor.process(&Block::new(0, FRAMES, RATE)).unwrap();
    assert!(m.processor.hand_over());
    // A change committed while the ahead pass holds its steps waits.
    let extra = m.controller.add(Through).unwrap();
    m.controller.commit().unwrap();
    m.processor.process(&Block::new(64, FRAMES, RATE)).unwrap();
    assert!(m.processor.changes_waiting(), "not taken in while held");
    assert!(m.processor.take_back());
    m.processor.process(&Block::new(128, FRAMES, RATE)).unwrap();
    assert!(!m.processor.changes_waiting());
    let _ = extra;
}

#[test]
fn a_render_under_way_keeps_its_steps_until_it_ends() {
    let mut m = song(1, 0);
    m.processor.process(&Block::new(0, FRAMES, RATE)).unwrap();
    let mut pass = m.processor.ahead_pass(0);
    assert!(m.processor.hand_over());
    assert!(pass.begin());
    assert!(!m.processor.take_back(), "still rendering: not back yet");
    assert!(!m.processor.holds_everything());
    pass.end();
    assert!(!pass.begin(), "asked back: renders nothing more");
    m.processor.process(&Block::new(64, FRAMES, RATE)).unwrap();
    assert!(m.processor.holds_everything(), "back once the render ended");
}

#[test]
fn what_a_live_node_feeds_is_live_unless_it_is_a_substitute_and_outlets_are_as_asked() {
    let (mut g, _p) = graph(format(1), 16);
    let input = g.add(Through).unwrap();
    let fed = g.add(Smear::new(0)).unwrap();
    let clock = g.add(Clock).unwrap();
    let timed = g.add(Smear::new(0)).unwrap();
    g.connect(input, "out", fed, "in").unwrap();
    g.connect(clock, "out", timed, "in").unwrap();
    for node in [fed, timed] {
        g.set_ahead(node, true).unwrap();
    }
    assert!(!g.is_ahead(fed), "fed by a live node: live");
    assert!(!g.is_ahead(timed), "the clock is live too");
    g.set_substitute(clock).unwrap();
    assert!(g.is_ahead(timed), "the clock handed in: ahead");
}

/// DMX out of an ahead node into a live one: the lanes carry sound only,
/// so the source is live (and what feeds it).
#[test]
fn a_node_feeding_a_live_one_anything_but_sound_is_live() {
    struct Notes;
    impl Processor for Notes {
        fn name(&self) -> &'static str {
            "notes"
        }
        fn ports(&self) -> &[Port] {
            const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Dmx>("dmx")];
            PORTS
        }
        fn process(&mut self, _: &Block, _: &Inputs<'_>, _: &mut Outputs<'_>) {}
    }
    let (mut g, _p) = graph(format(1), 16);
    let source = g.add(Tone { n: 0, step: 3 }).unwrap();
    let notes = g.add(Notes).unwrap();
    let outlet = g.add_outlet::<Dmx>().unwrap();
    g.connect(source, "out", notes, "in").unwrap();
    g.connect(notes, "dmx", outlet, "in").unwrap();
    g.set_ahead(source, true).unwrap();
    g.set_ahead(notes, true).unwrap();
    assert!(!g.is_ahead(notes), "its DMX goes to a live outlet");
    assert!(g.is_ahead(source), "its sound reaches a live node: a lane");
}

/// A processor that says it never may be rendered ahead: live though
/// asked, and so is everything it feeds; what feeds it stays ahead (its
/// sound a lane).
#[test]
fn a_processor_that_never_goes_ahead_is_live_with_what_it_feeds() {
    struct Outside;
    impl Processor for Outside {
        fn name(&self) -> &'static str {
            "outside"
        }
        fn ports(&self) -> &[Port] {
            const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];
            PORTS
        }
        fn never_ahead(&self) -> bool {
            true
        }
        fn process(&mut self, _: &Block, _: &Inputs<'_>, _: &mut Outputs<'_>) {}
    }
    let (mut g, _p) = graph(format(1), 16);
    let source = g.add(Tone { n: 0, step: 3 }).unwrap();
    let outside = g.add(Outside).unwrap();
    let after = g.add(Smear::new(0)).unwrap();
    g.connect(source, "out", outside, "in").unwrap();
    g.connect(outside, "out", after, "in").unwrap();
    for node in [source, outside, after] {
        g.set_ahead(node, true).unwrap();
    }
    assert!(g.is_ahead(source), "what feeds it stays ahead");
    assert!(!g.is_ahead(outside), "it never goes ahead");
    assert!(!g.is_ahead(after), "nor what it feeds");
}

mod groups;

#[test]
fn export_includes_feeds_and_preserves_delay_compensation() {
    let mut m = song(1, 4);
    m.controller.for_export();
    m.controller.commit().unwrap();
    let mut printed = Vec::new();
    for b in 0..100 {
        // Playback starts and stops during a print.
        m.controller.workers().set_serial_export((20..60).contains(&b));
        m.processor.process(&Block::new(b * u64::from(FRAMES), FRAMES, RATE)).unwrap();
        take(&m, &mut printed);
    }
    assert_eq!(printed, whole(100));
}

#[test]
fn ready_ahead_steps_keep_substitutes_and_delayed_feeds_across_handovers() {
    let blocks = 257;
    let expected = whole(blocks);
    for workers in [1, 3, 7] {
        let played = split(blocks, 4, workers, &[1, 7, 8, 31, 60]);
        assert_eq!(first_difference(&expected, &played), None, "{workers} helpers");
    }
}
