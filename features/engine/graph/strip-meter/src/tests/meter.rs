//! A strip's meter, called by hand: a known sine reads the level worked out
//! by hand (peak the amplitude, RMS the amplitude over √2); the hold falls
//! by `mixer::HOLD_DECAY` a block; clipped blocks are counted; nothing is
//! allocated. Correlation every block; loudness (EBU Tech 3341 signals,
//! made here) and true peak where the meter measures them, still allocating
//! nothing for as long as it runs.

use crate::StripMeter;
use audio::Audio;
use processor::{Format, Rig};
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
    run_on(StripMeter::new(), blocks, fill)
}

/// [`run`] on a meter that measures loudness too.
fn run_loud(blocks: usize, fill: impl Fn(usize, usize) -> f32) -> Vec<mixer::Levels> {
    run_on(StripMeter::with_loudness(48_000.0), blocks, fill)
}

fn run_on(
    (controller, mut meter): (crate::StripMeterController, crate::StripMeterProcessor),
    blocks: usize,
    fill: impl Fn(usize, usize) -> f32,
) -> Vec<mixer::Levels> {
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

/// Ten seconds: the gates and the 3 s window filled many times over.
const TEN_SECONDS: usize = 1000;

#[test]
fn integrated_reads_minus_23_for_the_reference_tone() {
    // EBU Tech 3341 case 1: a 1 kHz sine at -23 dBFS on both sides reads
    // -23 LUFS momentary, short-term and integrated, within 0.1.
    let amplitude = 10_f32.powf(-23.0 / 20.0);
    let last = *run_loud(TEN_SECONDS, |n, _| sine(n, amplitude)).last().expect("read");
    let loudness = last.loudness.expect("it measures loudness");
    for (what, lufs) in [
        ("momentary", loudness.momentary),
        ("short-term", loudness.short_term),
        ("integrated", loudness.integrated),
    ] {
        assert!((lufs + 23.0).abs() < 0.1, "{what}: {lufs}");
    }
}

#[test]
fn the_gates_leave_out_silence_and_what_is_far_quieter() {
    // Tech 3341 case 3 in short: -36 dBFS for 10 s, -23 for 10 s, then
    // silence for 10 s: the relative gate drops the -36 part, the absolute
    // gate the silence, so integrated is the loud part's -23.
    let quiet = 10_f32.powf(-36.0 / 20.0);
    let loud = 10_f32.powf(-23.0 / 20.0);
    let block = FRAMES as usize;
    let last = *run_loud(3 * TEN_SECONDS, |n, _| match n / (TEN_SECONDS * block) {
        0 => sine(n, quiet),
        1 => sine(n, loud),
        _ => 0.0,
    })
    .last()
    .expect("read");
    let integrated = last.loudness.expect("measured").integrated;
    assert!((integrated + 23.0).abs() < 0.1, "{integrated}");
}

#[test]
fn true_peak_catches_an_intersample_over() {
    // A quarter-rate sine a quarter cycle off its crest: every sample at
    // ±1 (0 dBFS), the wave between them at √2 (+3 dBTP).
    let wave =
        |n: usize, _| ((n as f64 * std::f64::consts::FRAC_PI_2 + std::f64::consts::FRAC_PI_4).sin() * std::f64::consts::SQRT_2) as f32;
    let last = *run_loud(100, wave).last().expect("read");
    assert!(
        (last.peak_left - 1.0).abs() < 1e-5,
        "the samples' peak is 0 dBFS: {}",
        last.peak_left
    );
    let true_peak = last.loudness.expect("measured").true_peak;
    assert!(true_peak > 2.5 && true_peak < 3.5, "the true peak is about +3 dBTP: {true_peak}");
}

#[test]
fn correlation_is_one_for_a_mono_pair_minus_one_inverted_and_zero_silent() {
    let same = run(2, |n, _| sine(n, 0.5));
    let inverted = run(2, |n, channel| if channel == 0 { sine(n, 0.5) } else { -sine(n, 0.5) });
    let silent = run(2, |_, _| 0.0);
    assert!((same[1].correlation - 1.0).abs() < 1e-6, "{}", same[1].correlation);
    assert!((inverted[1].correlation + 1.0).abs() < 1e-6, "{}", inverted[1].correlation);
    assert_eq!(silent[1].correlation, 0.0);
}

#[test]
fn a_meter_without_loudness_reads_none() {
    assert_eq!(run(2, |n, _| sine(n, 0.5))[1].loudness, None);
}

/// With and without loudness, over blocks that clip: a block allocates
/// nothing (`run_on` counts the allocator around every run).
#[test]
fn a_block_allocates_nothing_with_or_without_loudness() {
    let _ = run(20, |n, _| sine(n, 0.5));
    let _ = run_loud(20, |n, channel| sine(n, if channel == 0 { 0.5 } else { 1.5 }));
}

/// `blocks` blocks of a sine at `amplitude` through a meter being tested
/// as it's told things in between.
struct Playing(crate::StripMeterProcessor, Rig, Block);

impl Playing {
    fn play(&mut self, blocks: usize, amplitude: f32) {
        let Playing(meter, rig, block) = self;
        for _ in 0..blocks {
            rig.clear_inputs(FRAMES);
            for channel in 0..2 {
                for (k, sample) in rig.input::<Audio>(0).unwrap().channel_mut(channel).iter_mut().enumerate() {
                    *sample = sine(k, amplitude);
                }
            }
            architect::rt::assert_no_alloc(|| rig.run(meter, block));
            *block = block.next();
        }
    }
}

fn playing() -> (crate::StripMeterController, Playing) {
    let (controller, meter) = StripMeter::with_loudness(48_000.0);
    let rig = Rig::new(&meter, &FORMAT);
    (controller, Playing(meter, rig, Block::new(0, FRAMES, RATE)))
}

#[test]
fn measured_afresh_the_loud_part_before_is_forgotten() {
    let (controller, mut playing) = playing();
    // Clipping and loud, then afresh, then quiet: the quiet part alone.
    playing.play(500, 1.2);
    let loud = controller.levels();
    assert!(loud.clips > 0 && loud.loudness.unwrap().integrated > 0.0);
    controller.measure_afresh();
    playing.play(500, 0.1);
    let quiet = controller.levels();
    let loudness = quiet.loudness.unwrap();
    assert_eq!(quiet.clips, 0);
    assert!((loudness.integrated + 20.0).abs() < 0.1, "{}", loudness.integrated);
    assert!((loudness.true_peak + 20.0).abs() < 0.2, "{}", loudness.true_peak);
}

#[test]
fn a_reference_heard_in_the_mixs_place_leaves_the_mixs_loudness_as_it_was() {
    let (controller, mut playing) = playing();
    let integrated = || controller.levels().loudness.unwrap().integrated;
    playing.play(500, 0.1);
    controller.measure_aside(true);
    playing.play(500, 0.8);
    assert!((integrated() + 1.94).abs() < 0.1, "the reference's own: {}", integrated());
    controller.measure_aside(false);
    playing.play(100, 0.1);
    assert!((integrated() + 20.0).abs() < 0.1, "the mix's: {}", integrated());
}

/// A stopped window keeps every controller and its last snapshot. Resume
/// reading only once a second of audio has gone through all 256 strips.
#[test]
fn the_audio_thread_never_waits_for_the_window() {
    let (window, mut meters): (Vec<_>, Vec<_>) = (0..256).map(|_| StripMeter::new()).unzip();
    let before: Vec<_> = window.iter().map(|strip| strip.levels()).collect();
    let (done, finished) = std::sync::mpsc::channel();
    let audio = std::thread::spawn(move || {
        let mut rig = Rig::new(&meters[0], &FORMAT);
        let mut block = Block::new(0, FRAMES, RATE);
        rig.clear_inputs(FRAMES);
        rig.input::<Audio>(0).unwrap().channel_mut(0).fill(1.25);
        for _ in 0..100 {
            for meter in &mut meters {
                rig.run(meter, &block);
            }
            block = block.next();
        }
        done.send(()).unwrap();
        meters
    });
    finished
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("audio stalled with no reader");
    let _meters = audio.join().unwrap();
    assert!(before.iter().all(|levels| levels.clips == 0));
    assert!(window.iter().all(|strip| strip.levels().clips == 100));
}

/// Release diagnostic with a prefilled input. Includes the controller
/// read and the rig's dispatch, excludes allocation and tone generation.
#[test]
#[ignore = "measure in a quiet release slot"]
fn active_strip_cost() {
    for loudness in [false, true] {
        let (controller, mut meter) = if loudness {
            StripMeter::with_loudness(48_000.)
        } else {
            StripMeter::new()
        };
        let mut rig = Rig::new(&meter, &FORMAT);
        for channel in 0..2 {
            for (i, sample) in rig.input::<Audio>(0).unwrap().channel_mut(channel).iter_mut().enumerate() {
                *sample = sine(i, 0.25);
            }
        }
        let mut block = Block::new(0, FRAMES, RATE);
        let mut play = || {
            rig.run(&mut meter, &block);
            std::hint::black_box(controller.levels());
            block = block.next();
        };
        for _ in 0..500 {
            play();
        }
        let mut samples = [0.; 9];
        for sample in &mut samples {
            let start = std::time::Instant::now();
            for _ in 0..2000 {
                play();
            }
            *sample = start.elapsed().as_secs_f64() * 1e6 / 2000.;
        }
        samples.sort_by(f64::total_cmp);
        eprintln!("loudness={loudness}, median {:.3} us per {FRAMES} frames", samples[4]);
    }
}
