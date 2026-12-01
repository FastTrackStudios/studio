//! A strip's meter, called by hand: a known sine reads the level worked out
//! by hand (peak the amplitude, RMS the amplitude over √2); the hold falls
//! by `mixer::HOLD_DECAY` a block; clipped blocks are counted; nothing is
//! allocated.

use audio::Audio;
use processor::{Format, Rig};
use strip_meter::StripMeter;
use time::{Block, SampleRate};

architect::rt::count_allocations!();

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 480;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

/// A 1 kHz sine at `amplitude` (48 frames a cycle: its crest falls on a frame).
fn sine(n: usize, amplitude: f32) -> f32 {
    ((n as f64 / 48.0 * std::f64::consts::TAU).sin() as f32) * amplitude
}

/// Run `blocks` blocks of `fill(frame, channel)` through a meter: its readings, block by block.
fn run(blocks: usize, fill: impl Fn(usize, usize) -> f32) -> Vec<mixer::Levels> {
    let (controller, mut meter) = StripMeter::new();
    let mut rig = Rig::new(&meter, &FORMAT);
    let mut block = Block::new(0, FRAMES, RATE);
    let mut readings = Vec::new();
    for n in 0..blocks {
        rig.clear_inputs(FRAMES);
        for channel in 0..2 {
            for (k, sample) in rig.input::<Audio>(0).unwrap().channel_mut(channel).iter_mut().enumerate() {
                *sample = fill(n * FRAMES as usize + k, channel);
            }
        }
        architect::rt::assert_no_alloc(|| rig.run(&mut meter, &block));
        readings.push(controller.levels());
        block = block.next();
    }
    readings
}

#[test]
fn a_sine_at_minus_6_db_reads_its_peak_and_rms() {
    let amplitude = 10_f32.powf(-6.0 / 20.0);
    let readings = run(4, |n, channel| {
        if channel == 0 {
            sine(n, amplitude)
        } else {
            sine(n, amplitude * 0.5)
        }
    });
    let last = readings.last().unwrap();
    assert!((last.peak_left - amplitude).abs() < 1e-6, "{}", last.peak_left);
    assert!((last.peak_right - amplitude * 0.5).abs() < 1e-6);
    // Ten whole cycles a block: the RMS is the amplitude over √2.
    let rms = amplitude / std::f32::consts::SQRT_2;
    assert!((last.rms_left - rms).abs() < 1e-5, "{} against {rms}", last.rms_left);
    assert!((last.rms_right - rms * 0.5).abs() < 1e-5);
    assert_eq!(
        (last.hold_left, last.clips),
        (last.peak_left, 0),
        "a steady sine holds its peak, and never clips"
    );
}

#[test]
fn the_hold_falls_by_the_hold_decay_a_block_after_the_sound_stops() {
    let readings = run(6, |n, _| if n < FRAMES as usize { sine(n, 0.5) } else { 0.0 });
    assert_eq!(readings[1].peak_left, 0.0, "silent after the first block");
    let mut hold = readings[0].hold_left;
    for reading in &readings[1..] {
        hold *= mixer::HOLD_DECAY;
        assert_eq!(reading.hold_left, hold);
    }
}

#[test]
fn every_block_over_full_scale_is_counted_and_a_reader_holds_the_clip() {
    // Over full scale in blocks 1 and 3.
    let readings = run(5, |n, _| {
        if [1, 3].contains(&(n / FRAMES as usize)) {
            sine(n, 1.5)
        } else {
            sine(n, 0.5)
        }
    });
    let clips: Vec<u64> = readings.iter().map(|r| r.clips).collect();
    assert_eq!(clips, [0, 1, 1, 2, 2]);
    // A reader that acknowledged the first clip still sees the second.
    assert!(readings[4].clipped_since(1));
    assert!(!readings[4].clipped_since(2), "cleared once acknowledged");
    assert!(!readings[4].clipped(), "the last block itself didn't clip");
}
