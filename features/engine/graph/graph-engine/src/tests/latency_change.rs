//! A processor's latency changing while the graph plays: its controller
//! says the new latency, the graph compensates it from the next commit's
//! first block, and the processor switches on that same block
//! (`Processor::compensate`). Two paths from one source stay sample-aligned
//! before and after; for the Δ frames after the change a path whose delay
//! grew by Δ plays silence (what its line held follows it), and nothing is
//! allocated on the audio thread.

use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

use crate::graph;
use audio::Audio;
use processor::{Format, Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};

// The counting allocator is installed once for the crate's tests, in `src/tests.rs`.
const FRAMES: u32 = 64;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 1,
    events: 8,
};
const RATE: SampleRate = SampleRate::constant(48_000);
const EVERY: u64 = 1_000;

/// An impulse every [`EVERY`] frames.
struct Clicks;

impl Processor for Clicks {
    fn name(&self) -> &'static str {
        "clicks"
    }
    fn ports(&self) -> &[Port] {
        const PORTS: &[Port] = &[Port::output::<Audio>("out")];
        PORTS
    }
    fn process(&mut self, block: &Block, _: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let Some(out) = outputs.get_mut::<Audio>(0) else { return };
        for (k, sample) in out.channel_mut(0)[..block.frames as usize].iter_mut().enumerate() {
            if (block.start + k as u64).is_multiple_of(EVERY) {
                *sample = 1.0;
            }
        }
    }
}

/// A lookahead: delays its sound by the latency it was granted, and says
/// the one it wants through its controller (`wanted`).
struct Lookahead {
    wanted: Arc<AtomicU32>,
    granted: Option<u32>,
    line: Vec<f32>,
    at: usize,
}

impl Lookahead {
    fn delay(&self) -> usize {
        self.granted.unwrap_or_else(|| self.wanted.load(Ordering::Relaxed)) as usize
    }
}

impl Processor for Lookahead {
    fn name(&self) -> &'static str {
        "lookahead"
    }
    fn ports(&self) -> &[Port] {
        const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];
        PORTS
    }
    fn latency(&self) -> u32 {
        self.wanted.load(Ordering::Relaxed)
    }
    fn compensate(&mut self, frames: u32) {
        self.granted = Some(frames);
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let (delay, size) = (self.delay(), self.line.len());
        for k in 0..block.frames as usize {
            self.line[self.at] = input.channel(0)[k];
            out.channel_mut(0)[k] = self.line[(self.at + size - delay) % size];
            self.at = (self.at + 1) % size;
        }
    }
}

#[test]
fn two_paths_stay_aligned_when_a_lookahead_changes_while_playing_without_allocating() {
    let (mut graph, mut player) = graph(FORMAT, 8);
    let wanted = Arc::new(AtomicU32::new(100));
    let clicks = graph.add(Clicks).unwrap();
    let lookahead = graph
        .add(Lookahead {
            wanted: wanted.clone(),
            granted: None,
            line: vec![0.0; 2_048],
            at: 0,
        })
        .unwrap();
    let (through, straight) = (graph.add_outlet::<Audio>().unwrap(), graph.add_outlet::<Audio>().unwrap());
    graph.connect(clicks, "out", lookahead, "in").unwrap();
    graph.connect(lookahead, "out", through, "in").unwrap();
    graph.connect(clicks, "out", straight, "in").unwrap();
    graph.commit().unwrap();
    let (mut heard_through, mut heard_straight) = (Vec::with_capacity(800 * FRAMES as usize), Vec::with_capacity(800 * FRAMES as usize));
    let mut block = Block::new(0, FRAMES, RATE);
    let mut changed_at = None;
    architect::rt::assert_no_alloc(|| {
        for _ in 0..400 {
            player.process(&block).unwrap();
            heard_through.extend_from_slice(&player.output::<Audio>(through, 0).unwrap().channel(0)[..FRAMES as usize]);
            heard_straight.extend_from_slice(&player.output::<Audio>(straight, 0).unwrap().channel(0)[..FRAMES as usize]);
            block = block.next();
        }
    });
    // The control side, between two stretches of playing: the controller
    // says 300 and the graph compensates it (committing allocates: it's the
    // control side's).
    // The processor hears its new lookahead ten blocks before the graph
    // commits (a slow control thread): it keeps the latency it was granted
    // until the commit's first block, so nothing is heard out of line.
    wanted.store(300, Ordering::Relaxed);
    architect::rt::assert_no_alloc(|| {
        for _ in 0..10 {
            player.process(&block).unwrap();
            heard_through.extend_from_slice(&player.output::<Audio>(through, 0).unwrap().channel(0)[..FRAMES as usize]);
            heard_straight.extend_from_slice(&player.output::<Audio>(straight, 0).unwrap().channel(0)[..FRAMES as usize]);
            block = block.next();
        }
    });
    graph.set_latency(lookahead, 300).unwrap();
    graph.commit().unwrap();
    changed_at.get_or_insert(block.start);
    architect::rt::assert_no_alloc(|| {
        for _ in 0..390 {
            player.process(&block).unwrap();
            heard_through.extend_from_slice(&player.output::<Audio>(through, 0).unwrap().channel(0)[..FRAMES as usize]);
            heard_straight.extend_from_slice(&player.output::<Audio>(straight, 0).unwrap().channel(0)[..FRAMES as usize]);
            block = block.next();
        }
    });
    graph.collect();
    let clicks = |heard: &[f32]| {
        heard
            .iter()
            .enumerate()
            .filter(|(_, s)| **s != 0.0)
            .map(|(k, _)| k as u64)
            .collect::<Vec<_>>()
    };
    let change = changed_at.unwrap();
    // Δ = 200 frames after the change are the move itself: the graph's
    // line, 200 longer, plays them silent; the lookahead, replaying its
    // own history, may sound in them. Outside them every click lands on
    // the same frame on both paths.
    let outside = |heard: &[f32]| {
        clicks(heard)
            .into_iter()
            .filter(|k| *k < change || *k >= change + 200)
            .collect::<Vec<_>>()
    };
    let (through, straight) = (outside(&heard_through), outside(&heard_straight));
    assert_eq!(through, straight, "the two paths land every click on the same frame");
    assert!(
        heard_straight[change as usize..change as usize + 200].iter().all(|s| *s == 0.0),
        "the lengthened line plays Δ frames of silence"
    );
    let before: Vec<u64> = through.iter().copied().filter(|k| *k < change).collect();
    let after: Vec<u64> = through.iter().copied().filter(|k| *k >= change + 300).collect();
    assert!(before.iter().all(|k| k % EVERY == 100), "100 frames late before: {before:?}");
    assert!(after.iter().all(|k| k % EVERY == 300), "300 frames late after: {after:?}");
    assert!(!before.is_empty() && !after.is_empty());
    assert_eq!(player.latency(), 300);
}

/// An effect with a latency, resting while nobody hears it: it isn't run,
/// and what is heard beside it stays on the same frame, asleep and awake.
/// One parked (another song's, made ready) doesn't hold the graph back.
#[test]
fn an_effect_at_rest_leaves_what_is_heard_where_it_was() {
    let (mut graph, mut player) = graph(FORMAT, 8);
    let clicks = graph.add(Clicks).unwrap();
    let lookahead = graph
        .add(Lookahead {
            wanted: Arc::new(AtomicU32::new(100)),
            granted: None,
            line: vec![0.0; 2_048],
            at: 0,
        })
        .unwrap();
    let heard = graph.add_outlet::<Audio>().unwrap();
    graph.connect(clicks, "out", lookahead, "in").unwrap();
    graph.connect(lookahead, "out", heard, "in").unwrap();
    graph.connect(clicks, "out", heard, "in").unwrap();
    let mut block = Block::new(0, FRAMES, RATE);
    let mut clicks_in = |player: &mut crate::GraphProcessor| {
        let mut clicks = Vec::new();
        for _ in 0..40 {
            player.process(&block).unwrap();
            let sound = player.output::<Audio>(heard, 0).unwrap();
            let at = |k: usize| (block.start + k as u64) % EVERY;
            clicks.extend(
                (0..FRAMES as usize)
                    .filter(|k| sound.channel(0)[*k] != 0.0)
                    .map(|k| (at(k), sound.channel(0)[k])),
            );
            block = block.next();
        }
        clicks.dedup();
        clicks
    };
    graph.commit().unwrap();
    assert_eq!(
        (clicks_in(&mut player), player.latency()),
        (vec![(100, 2.0)], 100),
        "both, together"
    );
    graph.rest(lookahead, true).unwrap();
    graph.commit().unwrap();
    assert_eq!(
        (clicks_in(&mut player), player.latency()),
        (vec![(100, 1.0)], 100),
        "the other, where it was"
    );
    graph.rest(lookahead, false).unwrap();
    graph.commit().unwrap();
    assert_eq!(clicks_in(&mut player).last(), Some(&(100, 2.0)), "both again");
    graph.park(lookahead, true).unwrap();
    graph.commit().unwrap();
    clicks_in(&mut player);
    assert_eq!(player.latency(), 0, "parked: nothing waits for it");
}

#[test]
fn preparing_ports_is_repeatable_and_leaves_no_signal_or_clock() {
    let (mut graph, _player) = graph(FORMAT, 12);
    let budget = realtime_thread::resident::Budget::new(64 << 10);
    graph.keep_audio_resident(budget.clone());
    graph.add_outlet::<Audio>().unwrap();
    graph.add_outlet::<transport::Timeline>().unwrap();
    let bytes = budget.bytes();
    graph.prepare_live_ports();
    graph.prepare_live_ports();
    assert_eq!(budget.bytes(), bytes);
    let audio = graph.staged[0].inputs[0].get::<Audio>().unwrap();
    assert!(audio.channel(0).iter().all(|sample| *sample == 0.0));
    let clock = graph.staged[1].inputs[0].get::<transport::Timeline>().unwrap();
    assert!(clock.is_empty());
    assert_eq!(clock.dropped(), 0);
    graph.commit().unwrap();
    graph.prepare_live_ports();
}

#[test]
fn monitor_paths_keep_their_own_delays_without_moving_playback_and_allocates_nothing() {
    for frames in [32, 64] {
        let (mut graph, mut player) = graph(FORMAT, 12);
        let clicks = graph.add(Clicks).unwrap();
        let main = graph.add_outlet::<Audio>().unwrap();
        graph.connect(clicks, "out", main, "in").unwrap();
        for delay in [7, 241, 431] {
            let effect = graph
                .add(Lookahead {
                    wanted: Arc::new(AtomicU32::new(delay)),
                    granted: None,
                    line: vec![0.0; 512],
                    at: 0,
                })
                .unwrap();
            let out = if delay == 241 {
                graph.add_outlet::<Audio>().unwrap()
            } else {
                graph.add_monitor_output(0, 1, 1.0).unwrap()
            };
            graph.connect(clicks, "out", effect, "in").unwrap();
            graph.connect(effect, "out", out, "in").unwrap();
        }
        graph.commit().unwrap();
        assert_eq!(graph.latency(), 241);
        let mut out = audio::AudioBuffer::new(1, frames);
        architect::rt::assert_no_alloc(|| {
            for start in (0..512).step_by(frames as usize) {
                let block = Block::new(start, frames, RATE);
                player.process_into::<Audio>(&block, main, &mut out).unwrap();
                player.mix_device_outputs(&mut out, frames);
                for (i, &v) in out.channel(0).iter().enumerate() {
                    assert_eq!(v, if matches!(start + i as u64, 7 | 241 | 431) { 1.0 } else { 0.0 });
                }
            }
        });
    }
}

#[test]
fn adding_and_removing_a_monitor_tapers_only_the_input() {
    struct Held;
    impl Processor for Held {
        fn name(&self) -> &'static str {
            "held"
        }
        fn ports(&self) -> &[Port] {
            Clicks.ports()
        }
        fn process(&mut self, block: &Block, _: &Inputs<'_>, outputs: &mut Outputs<'_>) {
            outputs.get_mut::<Audio>(0).unwrap().channel_mut(0)[..block.frames as usize].fill(0.25);
        }
    }
    let (mut graph, mut player) = graph(FORMAT, 8);
    let voice = graph.add(Held).unwrap();
    let clicks = graph.add(Clicks).unwrap();
    let main = graph.add_outlet::<Audio>().unwrap();
    graph.connect(clicks, "out", main, "in").unwrap();
    graph.commit().unwrap();
    let mut out = audio::AudioBuffer::new(1, 32);
    let mut block = Block::new(968, 32, RATE);
    let mut heard = Vec::with_capacity(224);
    let mut play = |blocks: usize| {
        architect::rt::assert_no_alloc(|| {
            for _ in 0..blocks {
                player.process_into::<Audio>(&block, main, &mut out).unwrap();
                player.mix_device_outputs(&mut out, 32);
                heard.extend_from_slice(out.channel(0));
                block = block.next();
            }
        })
    };
    play(1);
    let path = graph.add_monitor_output(0, 1, 1.).unwrap();
    graph.connect(voice, "out", path, "in").unwrap();
    graph.commit().unwrap();
    play(3);
    graph.remove(path).unwrap();
    graph.commit().unwrap();
    play(3);
    assert_eq!(heard[32], 1.0);
    heard[32] -= 1.;
    assert_eq!(heard[96], 0.25);
    assert_eq!(heard[192], 0.);
    assert!(heard.windows(2).all(|pair| (pair[0] - pair[1]).abs() <= 0.25 / 64.));
}
