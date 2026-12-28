//! A synced pre-delay follows the transport's tempo from the reverb's
//! `timeline` input, as the plug-in's followed the host's: an eighth note
//! is 250 ms at 120 bpm and 500 ms at 60, the tail's first sound that long
//! after the click. With no timeline (run by hand) it plays its free time.

use crate::{Reverb, Values};
use audio::Audio;
use processor::{Format, Rig};
use reverb::id;
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent};

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 512;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

/// All wet, its pre-delay synced to an eighth note (or free at 20 ms).
fn eighth_pre_delay() -> Values {
    let mut values = Values::default();
    let at = |name: &str| reverb::position(name).expect("a reverb parameter");
    values.0[at(id::MIX)] = 1.0;
    values.0[at(id::PREDELAY_SYNC)] = 1.0;
    // An eighth: its place among the note values (`dsp_core::time::MusicalTime::ALL`).
    values.0[at(id::PREDELAY_NOTE)] = 9.0;
    values
}

fn at_tempo(bpm: f64, start: u64) -> TimelineEvent {
    TimelineEvent {
        offset: 0,
        position: Samples(i64::try_from(start).expect("a short test")),
        playing: true,
        bpm,
        quarters_past: 0.0,
        metronome: false,
        rate: 1.0,
        fraction: 0.0,
        looping: Default::default(),
        meter: Default::default(),
    }
}

#[test]
fn the_tail_it_tells_of_follows_the_parameters_and_the_tempo() {
    let mut values = Values::default();
    let at = |name: &str| reverb::position(name).expect("a reverb parameter");
    values.0[at(id::DECAY_MODE)] = 2.0;
    // A whole note: 2 s at 120 bpm, 4 s at 60.
    let whole = (0..32)
        .find(|n| (dsp_core::time::MusicalTime::from_param(*n).millis_at(120.0) - 2_000.0).abs() < 1.0)
        .expect("a whole note");
    values.0[at(id::DECAY_NOTE)] = f64::from(whole);
    let (controller, mut reverb) = Reverb::with_values(values, RATE, FRAMES);
    let mut rig = Rig::new(&reverb, &FORMAT);
    let mut told = |bpm: f64, block: u64| {
        rig.clear_inputs(FRAMES);
        rig.input::<Timeline>(1).unwrap().push(at_tempo(bpm, block * u64::from(FRAMES)));
        rig.run(&mut reverb, &Block::new(block * u64::from(FRAMES), FRAMES, RATE));
        f64::from(controller.tail().overall)
    };
    let (fast, slow) = (told(120.0, 0), told(60.0, 1));
    assert!(
        (fast / 2.0 - 1.0).abs() < 0.15 && (slow / 4.0 - 1.0).abs() < 0.15,
        "{fast} s at 120, {slow} s at 60"
    );

    // A decay band moves the curve where it is, and only there.
    let before = controller.tail();
    values.0[at("drate_4")] = -12.0;
    controller
        .set_all(
            reverb::parameters()
                .iter()
                .enumerate()
                .map(|(n, p)| (n as u32, p.normalize(values.0[n]))),
        )
        .expect("no new chain");
    let after = controller.tail();
    let hz = values.0[at("dfreq_4")];
    assert!(after.at(hz) < 0.4 * before.at(hz), "{} s, was {}", after.at(hz), before.at(hz));
    assert!((after.at(hz / 32.0) / before.at(hz / 32.0) - 1.0).abs() < 0.1);
}

/// Where the reverb first sounds after a click on frame 1,000, the
/// transport at `bpm` (or no timeline).
fn first_sound(bpm: Option<f64>) -> usize {
    let (_, mut reverb) = Reverb::with_values(eighth_pre_delay(), RATE, FRAMES);
    let mut rig = Rig::new(&reverb, &FORMAT);
    let mut heard = Vec::new();
    let mut block = Block::new(0, FRAMES, RATE);
    while heard.len() < 48_000 {
        rig.clear_inputs(FRAMES);
        let start = block.start as usize;
        if (start..start + FRAMES as usize).contains(&1_000) {
            for channel in 0..2 {
                rig.input::<Audio>(0).unwrap().channel_mut(channel)[1_000 - start] = 1.0;
            }
        }
        if let Some(bpm) = bpm {
            rig.input::<Timeline>(1).unwrap().push(at_tempo(bpm, block.start));
        }
        rig.run(&mut reverb, &block);
        heard.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(0));
        block = block.next();
    }
    heard.iter().position(|s| s.abs() > 1e-6).expect("the reverb sounds")
}

#[test]
fn a_synced_pre_delay_follows_the_tempo() {
    let at_120 = first_sound(Some(120.0));
    let at_60 = first_sound(Some(60.0));
    // The tail starts at the pre-delay (the algorithm adds a few frames of
    // its own, the same at both tempos).
    assert!((1_000 + 12_000..1_000 + 12_000 + 2_000).contains(&at_120), "{at_120}");
    assert_eq!(at_60 - at_120, 12_000, "250 ms more at half the tempo");
}

#[test]
fn with_no_timeline_a_synced_pre_delay_plays_its_free_time() {
    let free = first_sound(None);
    // 20 ms (960 frames), the contract's default free pre-delay.
    assert!((1_000 + 960..1_000 + 960 + 2_000).contains(&free), "{free}");
    assert!(free < 1_000 + 12_000);
}

/// How long after a second of sound the gated reverb is still heard.
fn gated_for(bpm: f64) -> usize {
    let mut values = Values::default();
    let at = |name: &str| reverb::position(name).expect("a reverb parameter");
    values.0[at(id::MIX)] = 1.0;
    values.0[at(id::PREDELAY)] = 0.0;
    values.0[at(id::GATE)] = 1.0;
    values.0[at(id::GATE_SYNC)] = 1.0;
    let (_, mut reverb) = Reverb::with_values(values, RATE, FRAMES);
    let mut rig = Rig::new(&reverb, &FORMAT);
    let mut heard = Vec::new();
    let mut block = Block::new(0, FRAMES, RATE);
    while heard.len() < 3 * 48_000 {
        rig.clear_inputs(FRAMES);
        let start = heard.len();
        if start < 48_000 {
            for channel in 0..2 {
                for (k, x) in rig.input::<Audio>(0).unwrap().channel_mut(channel).iter_mut().enumerate() {
                    *x = ((start + k) as f32 * 0.31).sin() * 0.5;
                }
            }
        }
        rig.input::<Timeline>(1).unwrap().push(at_tempo(bpm, block.start));
        rig.run(&mut reverb, &block);
        heard.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(0));
        block = block.next();
    }
    heard.iter().rposition(|x| x.abs() > 1e-5).expect("the reverb sounds") - 48_000
}

#[test]
fn a_synced_gate_holds_a_note_at_the_tempo() {
    // A quarter: 500 ms at 120, a second at 60, and the time it takes to shut.
    let (fast, slow) = (gated_for(120.0), gated_for(60.0));
    assert!((24_000..34_000).contains(&fast), "{fast} frames at 120");
    assert!((slow - fast).abs_diff(24_000) < 1_200, "{slow} frames at 60, {fast} at 120");
}

/// With 4,132 frames of upstream delay, the first tempo arrives four
/// frames into a 32-frame callback and 36 into a 1,024-frame one.
#[test]
fn a_delayed_tempo_changes_the_reverb_on_the_same_sample_for_any_block_size() {
    fn played(frames: u32, stopped: bool) -> Vec<u32> {
        const DELAY: u32 = 4_132;
        let mut values = eighth_pre_delay();
        let at = |name: &str| reverb::position(name).unwrap();
        values.0[at(id::PROFILE)] = reverb::profiles::profile_index("room_medium").unwrap() as f64;
        values.0[at(id::DECAY_MODE)] = 2.0;
        values.0[at(id::DECAY_NOTE)] = 9.0;
        let (_controller, mut reverb) = Reverb::with_values(values, RATE, 1024);
        let mut rig = Rig::new(
            &reverb,
            &Format {
                max_frames: 1024,
                ..FORMAT
            },
        );
        let mut heard = Vec::new();
        let mut delay = processor::EventDelay::new(DELAY, 16);
        if stopped {
            for _ in 0..DELAY.div_ceil(frames) {
                rig.clear_inputs(frames);
                let events = rig.input::<Timeline>(1).unwrap();
                events.push(TimelineEvent {
                    playing: false,
                    ..at_tempo(165., 0)
                });
                delay.apply(events, frames);
            }
        }
        for start in (0..32_768).step_by(frames as usize) {
            rig.clear_inputs(frames);
            let offset = DELAY.saturating_sub(start);
            let events = rig.input::<Timeline>(1).unwrap();
            events.push(at_tempo(165., u64::from(start)));
            events.remember_start();
            delay.apply(events, frames);
            if offset < frames {
                let audio = rig.input::<Audio>(0).unwrap();
                for k in offset..frames {
                    audio.channel_mut(0)[k as usize] = ((start + k) % 97) as f32 / 97.0 - 0.5;
                }
            }
            rig.run(&mut reverb, &Block::new(u64::from(start), frames, RATE));
            for k in 0..frames as usize {
                for channel in 0..2 {
                    heard.push(rig.output::<Audio>(0).unwrap().channel(channel)[k].to_bits());
                }
            }
        }
        heard
    }

    let reference = played(32, false);
    assert!(reference.iter().any(|bits| f32::from_bits(*bits).abs() > 0.001));
    for frames in [64, 128, 1024] {
        let other = played(frames, true);
        let first = reference.iter().zip(&other).position(|(a, b)| a != b);
        assert_eq!(first, None, "first different stereo sample at {frames} frames");
    }
}
