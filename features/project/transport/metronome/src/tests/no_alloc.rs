//! `process` never allocates or frees, counted on the thread that runs it:
//! with no project followed, and following a tempo map with ramps and
//! meter changes while another thread keeps publishing new ones, through
//! seeks and loops going round.

use std::sync::atomic::{AtomicBool, Ordering};

use audio::Audio;
use processor::{Format, Processor, Rig};
use tempo_map::{TempoMap, TempoPoint, TempoShape, TimeSignature};
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent};

architect::rt::count_allocations!();

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 256;

/// A map with a ramp, a step and meter changes; `faster` moves every tempo.
fn song(faster: f64) -> TempoMap {
    let point = |at: f64, bpm: f64, signature: Option<TimeSignature>, shape: TempoShape| TempoPoint {
        signature,
        shape,
        ..TempoPoint::new(at, bpm * faster)
    };
    TempoMap::from_points(
        120.0 * faster,
        TimeSignature::COMMON,
        [
            point(1.0, 120.0, Some(TimeSignature::new(3, 4)), TempoShape::Linear),
            point(5.0, 200.0, Some(TimeSignature::new(6, 8)), TempoShape::Hold),
            point(9.0, 77.0, Some(TimeSignature::new(4, 4)), TempoShape::Bezier),
            point(20.0, 140.0, None, TempoShape::Hold),
        ],
    )
}

/// Block `n`'s timeline: playing on, sought every 300 blocks, and a loop
/// going round inside every 97th block.
fn timeline(n: i64) -> [Option<TimelineEvent>; 2] {
    let event = |offset: u32, position: i64| TimelineEvent {
        offset,
        position: Samples(position),
        playing: true,
        bpm: 400.0,
        quarters_past: 0.0,
        metronome: true,
        rate: 1.0,
        fraction: 0.0,
        looping: Default::default(),
        meter: Default::default(),
    };
    let position = (n / 300) * 1_000_003 % 2_000_000 - 50_000 + (n % 300) * i64::from(FRAMES);
    let round = (n % 97 == 0).then(|| event(FRAMES / 3, position - 40_000));
    [Some(event(0, position)), round]
}

/// Play `blocks` blocks with the allocator counting; the loudest sample.
fn play(metronome: &mut dyn Processor, blocks: i64) -> f32 {
    let mut rig = Rig::new(
        metronome,
        &Format {
            max_frames: FRAMES,
            channels: 2,
            events: 8,
        },
    );
    architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, FRAMES, RATE);
        let mut peak = 0.0_f32;
        for n in 0..blocks {
            rig.clear_inputs(FRAMES);
            if let Some(input) = rig.input::<Timeline>(0) {
                for event in timeline(n).into_iter().flatten() {
                    input.push(event);
                }
            }
            rig.run(metronome, &block);
            peak = rig
                .output::<Audio>(0)
                .map_or(peak, |out| out.channel(0).iter().fold(peak, |peak, sample| peak.max(sample.abs())));
            block = block.next();
        }
        peak
    })
}

#[test]
fn processing_allocates_nothing_with_no_project() {
    let (_controller, mut metronome) = crate::metronome(RATE);
    assert_eq!(play(&mut metronome, 10_000), crate::LEVEL, "it clicked");
}

#[test]
fn processing_allocates_nothing_while_the_tempo_map_changes() {
    let (controller, mut metronome) = crate::metronome(RATE);
    controller.follow(&song(1.0));
    let done = AtomicBool::new(false);
    let peak = std::thread::scope(|scope| {
        scope.spawn(|| {
            let maps = [song(1.0), song(1.3), song(0.7)];
            let mut published = 0_u32;
            while !done.load(Ordering::Relaxed) || published < 3 {
                controller.follow(&maps[published as usize % maps.len()]);
                published += 1;
            }
        });
        let peak = play(&mut metronome, 20_000);
        done.store(true, Ordering::Relaxed);
        peak
    });
    assert_eq!(peak, crate::LEVEL, "it clicked");
}
