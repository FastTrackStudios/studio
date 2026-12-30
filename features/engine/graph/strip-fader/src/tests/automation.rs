//! A strip's fader, called by hand: its automation is played on the frame,
//! whatever the block size. A volume ramp from 0 to -12 dB over a second
//! is the curve sample for sample at blocks of 32 to 1024 frames; a step
//! lands on its frame; a mute envelope mutes from its frame; trim-read
//! trims the fader and read replaces it; a pan envelope adds to the knob;
//! stopped, the value at the playhead plays; with no envelope it's the
//! strip's mix; and nothing is allocated, new envelopes included.

use crate::{Lane, Lanes, Settings, StripFader};
use audio::Audio;
use curve::{Point, Shape};
use processor::{Format, Rig};
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent};

architect::rt::count_allocations!();

const RATE: SampleRate = SampleRate::constant(48_000);
const BLOCKS: [u32; 8] = [32, 64, 100, 256, 333, 480, 512, 1024];
const LEVEL: f32 = 0.5;

fn unity() -> Settings {
    Settings {
        gain: 1.0,
        ..Settings::default()
    }
}

/// `frames` of a steady `LEVEL` through a fader set to `settings` playing
/// `lanes`, in blocks of `size`, the transport playing from 0 (or stopped at
/// `stopped_at`): each side out.
fn play(settings: Settings, lanes: Lanes, size: u32, frames: usize, stopped_at: Option<i64>) -> [Vec<f32>; 2] {
    let format = Format {
        max_frames: size,
        channels: 2,
        events: 8,
    };
    let (controller, mut fader) = StripFader::new(settings, RATE);
    controller.play(lanes).expect("room for one set");
    let mut rig = Rig::new(&fader, &format);
    let mut out = [
        Vec::with_capacity(frames + size as usize),
        Vec::with_capacity(frames + size as usize),
    ];
    let mut block = Block::new(0, size, RATE);
    architect::rt::assert_no_alloc(|| {
        while out[0].len() < frames {
            rig.clear_inputs(size);
            for channel in 0..2 {
                rig.input::<Audio>(0).unwrap().channel_mut(channel)[..size as usize].fill(LEVEL);
            }
            rig.input::<Timeline>(1).unwrap().push(TimelineEvent {
                offset: 0,
                position: Samples(stopped_at.unwrap_or(block.start as i64)),
                playing: stopped_at.is_none(),
                bpm: 120.0,
                quarters_past: 0.0,
                metronome: false,
                rate: 1.0,
                fraction: 0.0,
                looping: Default::default(),
                meter: Default::default(),
            });
            rig.run(&mut fader, &block);
            let played = rig.output::<Audio>(0).unwrap();
            for (channel, out) in out.iter_mut().enumerate() {
                out.extend_from_slice(&played.channel(channel)[..size as usize]);
            }
            block = block.next();
        }
    });
    for side in &mut out {
        side.truncate(frames);
    }
    out
}

fn lane(points: &[(f64, f64, Shape)]) -> Option<Lane> {
    Some(Lane {
        points: points
            .iter()
            .map(|&(at, value, shape)| Point {
                shape,
                ..Point::new(at, value)
            })
            .collect(),
        ..Lane::default()
    })
}

/// A fader-scaled volume envelope (REAPER's `VOLTYPE 1`) from 0 dB to
/// −12 dB over a second is heard as REAPER renders it: −5.6 dB halfway,
/// where a straight line in amplitude is at −4.1 dB.
#[test]
fn a_fader_scaled_ramp_is_heard_as_reaper_renders_it() {
    let scaling = curve::Scaling::Fader;
    let lanes = Lanes {
        volume: Some(Lane {
            points: vec![Point::new(0.0, scaling.to_curve(1.0)), Point::new(1.0, scaling.to_curve(0.25))],
            scaling,
        }),
        volume_replaces: true,
        ..Lanes::default()
    };
    let settings = Settings::UNITY;
    // REAPER 7's render of that ramp on a constant signal, at a quarter, half and three quarters.
    for (at, reaper) in [(0.25, 0.728_5), (0.5, 0.522_02), (0.75, 0.366_2)] {
        let gains = lanes.gains(&settings, at, f64::from(crate::BLOCK_FRAMES) / 48_000.0);
        let (left, right) = (gains.ll, gains.rr);
        assert!(
            (f64::from(left) - reaper).abs() < 2e-4 && left == right,
            "at {at}: {left} against REAPER's {reaper}"
        );
    }
}

#[test]
fn a_volume_ramp_to_minus_12_db_over_a_second_is_the_curve_sample_for_sample_at_every_block_size() {
    let low = 10_f64.powf(-12.0 / 20.0);
    let lanes = Lanes {
        volume: lane(&[(0.0, 1.0, Shape::Linear), (1.0, low, Shape::Linear)]),
        volume_replaces: true,
        ..Lanes::default()
    };
    // By hand: the contract's value at each frame's time, the balance law
    // centred (1 a side), applied in f32.
    let expected: Vec<f32> = (0..48_000)
        .map(|n| {
            let t = n as f64 / 48_000.0;
            let gain = 1.0 + (low - 1.0) * t;
            LEVEL * (1.0 * gain * 1.0) as f32
        })
        .collect();
    for size in BLOCKS {
        let [left, right] = play(unity(), lanes.clone(), size, 48_000, None);
        for (side, heard) in [("left", &left), ("right", &right)] {
            if let Some(k) = heard.iter().zip(&expected).position(|(a, b)| a.to_bits() != b.to_bits()) {
                panic!("blocks of {size}, {side}: frame {k}: {} against {}", heard[k], expected[k]);
            }
        }
    }
}

#[test]
fn a_step_lands_on_its_frame_at_every_block_size() {
    // Full until 0.5 s, then a quarter from frame 24,000: ramped into over
    // the 192 frames before it, as REAPER plays a square's step.
    let lanes = Lanes {
        volume: lane(&[(0.0, 1.0, Shape::Square), (0.5, 0.25, Shape::Linear)]),
        volume_replaces: true,
        ..Lanes::default()
    };
    for size in BLOCKS {
        let [left, _] = play(unity(), lanes.clone(), size, 30_000, None);
        assert!(left[..=23_808].iter().all(|s| *s == LEVEL), "blocks of {size}: full until the ramp");
        assert!(
            left[23_809..24_000].windows(2).all(|w| w[1] < w[0]),
            "blocks of {size}: down through the ramp"
        );
        assert!(
            left[24_000..].iter().all(|s| *s == LEVEL * 0.25),
            "blocks of {size}: a quarter from the frame on"
        );
    }
}

#[test]
fn a_mute_envelope_mutes_from_its_frame_over_a_4_ms_raised_cosine_and_back() {
    let lanes = Lanes {
        mute: lane(&[(0.0, 0.0, Shape::Square), (0.25, 1.0, Shape::Square), (0.375, 0.0, Shape::Square)]),
        ..Lanes::default()
    };
    let [left, _] = play(unity(), lanes, 333, 24_000, None);
    let share = |k: usize| (1.0 - (std::f64::consts::PI * k as f64 / 192.0).cos()) / 2.0;
    assert!(left[..12_000].iter().all(|s| *s == LEVEL), "full until the mute's point");
    for k in 0..192 {
        let want = (f64::from(LEVEL) * (1.0 - share(k))) as f32;
        assert!(
            (left[12_000 + k] - want).abs() < 1e-6,
            "into the mute, frame {k}: {} against {want}",
            left[12_000 + k]
        );
        let want = (f64::from(LEVEL) * share(k)) as f32;
        assert!(
            (left[18_000 + k] - want).abs() < 1e-6,
            "out of it, frame {k}: {} against {want}",
            left[18_000 + k]
        );
    }
    assert!(left[12_192..18_000].iter().all(|s| *s == 0.0), "silent once the ramp is down");
    assert!(left[18_192..].iter().all(|s| *s == LEVEL), "full once it's back");
}

#[test]
fn trim_read_trims_the_fader_and_read_replaces_it() {
    let half = Settings {
        gain: 0.5,
        ..Settings::default()
    };
    let steady = |replaces| Lanes {
        volume: lane(&[(0.0, 0.5, Shape::Linear)]),
        volume_replaces: replaces,
        ..Lanes::default()
    };
    let [trimmed, _] = play(half, steady(false), 256, 1_000, None);
    let [replaced, _] = play(half, steady(true), 256, 1_000, None);
    assert!(trimmed.iter().all(|s| *s == LEVEL * 0.25), "the fader at half, trimmed by half");
    assert!(replaced.iter().all(|s| *s == LEVEL * 0.5), "the envelope's half alone");
}

#[test]
fn a_pan_envelope_adds_to_the_knob() {
    let right = Settings {
        gain: 1.0,
        pan: 0.25,
        ..Settings::default()
    };
    let lanes = Lanes {
        pan: lane(&[(0.0, 0.25, Shape::Linear)]),
        ..Lanes::default()
    };
    let [left, right_side] = play(right, lanes, 256, 1_000, None);
    // Half right: the left side turned down to a half (the balance law), the right at unity.
    assert!(left.iter().all(|s| *s == LEVEL * 0.5));
    assert!(right_side.iter().all(|s| *s == LEVEL));
}

#[test]
fn stopped_the_value_at_the_playhead_plays() {
    let lanes = Lanes {
        volume: lane(&[(0.0, 1.0, Shape::Linear), (1.0, 0.0, Shape::Linear)]),
        volume_replaces: true,
        ..Lanes::default()
    };
    let [left, _] = play(unity(), lanes, 512, 2_048, Some(12_000));
    assert!(
        left.iter().all(|s| *s == LEVEL * (0.75_f64 as f32)),
        "a quarter of the way down: {}",
        left[0]
    );
}

#[test]
fn with_no_envelope_it_is_the_strips_mix() {
    let settings = Settings {
        gain: 0.7,
        pan: -0.3,
        inverted: true,
        ..Settings::UNITY
    };
    // At balance and 0 dB, each side by the strip's `Mix` (the balance law).
    let mix = mixer::Mix::of(-0.7, -0.3);
    let [left, right] = play(settings, Lanes::default(), 480, 2_000, None);
    assert!(left.iter().all(|s| *s == LEVEL * mix.left) && right.iter().all(|s| *s == LEVEL * mix.right));
}

/// A fader in a rig for blocks of `size`, room for `events` timeline events a block.
fn rig(size: u32, events: u32, lanes: Lanes) -> (crate::StripFaderController, crate::StripFaderProcessor, Rig) {
    let format = Format {
        max_frames: size,
        channels: 2,
        events,
    };
    let (controller, fader) = StripFader::new(unity(), RATE);
    controller.play(lanes).expect("room for one set");
    let rig = Rig::new(&fader, &format);
    (controller, fader, rig)
}

/// One block of a steady `LEVEL` at `events` (offset, position), playing: the left side.
fn block(rig: &mut Rig, fader: &mut crate::StripFaderProcessor, block: &Block, events: &[(u32, i64)], out: &mut Vec<f32>) {
    rig.clear_inputs(block.frames);
    for channel in 0..2 {
        rig.input::<Audio>(0).unwrap().channel_mut(channel)[..block.frames as usize].fill(LEVEL);
    }
    for &(offset, position) in events {
        rig.input::<Timeline>(1).unwrap().push(TimelineEvent {
            offset,
            position: Samples(position),
            playing: true,
            bpm: 120.0,
            quarters_past: 0.0,
            metronome: false,
            rate: 1.0,
            fraction: 0.0,
            looping: Default::default(),
            meter: Default::default(),
        });
    }
    rig.run(fader, block);
    out.extend_from_slice(&rig.output::<Audio>(0).unwrap().channel(0)[..block.frames as usize]);
}

fn steady(value: f64) -> Lanes {
    Lanes {
        volume: lane(&[(0.0, value, Shape::Linear)]),
        volume_replaces: true,
        ..Lanes::default()
    }
}

#[test]
fn an_edit_during_playback_does_not_step_and_allocates_nothing() {
    let size = 256;
    let (controller, mut fader, mut rig) = rig(size, 8, steady(1.0));
    let mut out = Vec::with_capacity(size as usize * 12);
    let mut at = Block::new(0, size, RATE);
    for half in 0..2 {
        if half == 1 {
            // The control side's edit (it allocates there, not here).
            controller.play(steady(0.25)).expect("room");
        }
        architect::rt::assert_no_alloc(|| {
            for _ in 0..6 {
                block(&mut rig, &mut fader, &at, &[(0, at.start as i64)], &mut out);
                at = at.next();
            }
        });
    }
    // The balance law at the centre: whatever it gives at the level, a quarter of it after.
    let from = out[0];
    let to = from * 0.25;
    let steps = (48_000.0 * crate::CROSSFADE_SECONDS) as f32;
    let largest = out.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0, f32::max);
    assert!(largest <= (from - to) / steps * 1.01, "a step of {largest}");
    assert!((out[6 * size as usize - 1] - from).abs() < 1e-6, "the old level up to the edit");
    let settled = 6 * size as usize + steps as usize;
    assert!(
        out[settled..].iter().all(|v| (v - to).abs() < 1e-6),
        "the new level after the crossfade"
    );
}

#[test]
fn a_mute_edit_lands_on_its_frame() {
    let size = 128;
    let (controller, mut fader, mut rig) = rig(
        size,
        8,
        Lanes {
            mute: lane(&[(0.0, 0.0, Shape::Square)]),
            ..Lanes::default()
        },
    );
    let mut out = Vec::with_capacity(size as usize * 4);
    let mut at = Block::new(0, size, RATE);
    for n in 0..4 {
        if n == 2 {
            let _ = controller.play(Lanes {
                mute: lane(&[(0.0, 1.0, Shape::Square)]),
                ..Lanes::default()
            });
        }
        block(&mut rig, &mut fader, &at, &[(0, at.start as i64)], &mut out);
        at = at.next();
    }
    assert!(out[..2 * size as usize].iter().all(|v| *v != 0.0));
    assert!(
        out[2 * size as usize..].iter().all(|v| *v == 0.0),
        "muted from the edit's first frame"
    );
}

#[test]
fn two_hundred_runs_in_a_block_all_play_and_a_loop_wrap_restarts_the_cursor_without_allocating() {
    let size = 1024;
    let ramp = Lanes {
        volume: lane(&[
            (0.0, 0.0, Shape::Linear),
            (0.01, 1.0, Shape::SlowStartEnd),
            (0.02, 0.5, Shape::Linear),
        ]),
        volume_replaces: true,
        ..Lanes::default()
    };
    let (_controller, mut fader, mut rig) = rig(size, 256, ramp.clone());
    // Every 5 frames a run: a loop wrapping back to 0 after 960 frames,
    // and locates back and forth.
    let events: Vec<(u32, i64)> = (0..200)
        .map(|n| (n * 5, if n % 2 == 0 { i64::from(n) * 5 } else { 960 - i64::from(n) * 3 }))
        .collect();
    let mut out = Vec::with_capacity(size as usize);
    let at = Block::new(0, size, RATE);
    architect::rt::assert_no_alloc(|| block(&mut rig, &mut fader, &at, &events, &mut out));
    for (k, heard) in out.iter().enumerate() {
        let (offset, position) = events.iter().rev().find(|(offset, _)| *offset as usize <= k).copied().unwrap();
        let seconds = (position + (k as i64 - i64::from(offset))) as f64 / 48_000.0;
        let left = ramp.gains(&unity(), seconds, f64::from(crate::BLOCK_FRAMES) / 48_000.0).ll;
        assert_eq!(heard.to_bits(), (LEVEL * left).to_bits(), "frame {k}");
    }
}

/// What a block costs with every lane moving (volume, pre-FX volume, pan,
/// pre-FX pan, mute), each of `points` points spread over ten seconds:
/// through the processor (cursors) and frame by frame through the
/// definition (`Lanes::gains`, a search per frame, what the fader did
/// before). A baseline for PERF.md, not a check; run it on purpose:
/// `cargo test --release -p strip-fader --test automation -- --ignored --nocapture cost_per_block`
#[test]
#[ignore = "a baseline, not a check"]
fn cost_per_block() {
    let size: u32 = 256;
    for points in [2_usize, 8, 64, 4_096] {
        let line: Vec<(f64, f64, Shape)> = (0..points)
            .map(|k| {
                (
                    k as f64 * 10.0 / points as f64,
                    if k % 2 == 0 { 0.2 } else { 0.8 },
                    Shape::SlowStartEnd,
                )
            })
            .collect();
        let lanes = Lanes {
            volume: lane(&line),
            trim: lane(&line),
            pan: lane(&line),
            pan_pre_fx: lane(&line),
            mute: lane(&line.iter().map(|&(at, _, shape)| (at, 0.0, shape)).collect::<Vec<_>>()),
            volume_replaces: true,
            pan_replaces: false,
            ..Lanes::default()
        };
        let blocks = 48_000 * 10 / size as usize;
        let (_controller, mut fader, mut rig) = rig(size, 8, lanes.clone());
        let mut out = Vec::with_capacity(size as usize * blocks);
        let mut at = Block::new(0, size, RATE);
        let started = std::time::Instant::now();
        for _ in 0..blocks {
            block(&mut rig, &mut fader, &at, &[(0, at.start as i64)], &mut out);
            at = at.next();
        }
        let cursor = started.elapsed().as_secs_f64() / blocks as f64;
        let started = std::time::Instant::now();
        let mut sum = 0.0_f32;
        for frame in 0..blocks * size as usize {
            sum += lanes
                .gains(&unity(), frame as f64 / 48_000.0, f64::from(crate::BLOCK_FRAMES) / 48_000.0)
                .ll;
        }
        let search = started.elapsed().as_secs_f64() / blocks as f64;
        std::hint::black_box(sum);
        println!(
            "{points:>5} points a lane: {:>6.2} µs a block through the processor, {:>6.2} µs searching every frame",
            cursor * 1e6,
            search * 1e6
        );
    }
}

/// A hand on the volume (automation 07): what it holds plays instead of
/// the envelope from the next block; let go, the fader glides back to the
/// envelope over the return; a trim multiplies the envelope.
#[test]
fn a_held_value_plays_and_a_release_glides_back_over_the_return_without_allocating() {
    use crate::{Held, Hold};
    let size = 128;
    let (controller, mut fader, mut rig) = rig(size, 8, steady(1.0));
    let mut out = Vec::with_capacity(size as usize * 8);
    let mut at = Block::new(0, size, RATE);
    let ret = 256;
    for n in 0..8 {
        match n {
            2 => controller.hold(Hold {
                volume: Held::Value(0.25),
                return_frames: ret,
                ..Hold::default()
            }),
            4 => controller.hold(Hold {
                return_frames: ret,
                ..Hold::default()
            }),
            _ => {}
        }
        architect::rt::assert_no_alloc(|| block(&mut rig, &mut fader, &at, &[(0, at.start as i64)], &mut out));
        at = at.next();
    }
    let size = size as usize;
    let unity = out[0];
    assert!(out[..2 * size].iter().all(|v| *v == unity), "the envelope before");
    assert!(
        out[2 * size..4 * size].iter().all(|v| (*v - unity * 0.25).abs() < 1e-7),
        "held from the block it was set"
    );
    // Gliding back over 256 frames: never a step, at the envelope after.
    let glide = &out[4 * size..4 * size + ret as usize + 1];
    assert!(
        glide
            .windows(2)
            .all(|pair| (pair[1] - pair[0]).abs() <= unity * 0.75 / ret as f32 * 1.01),
        "no step"
    );
    assert!(
        out[4 * size + ret as usize..].iter().all(|v| (*v - unity).abs() < 1e-7),
        "back to the envelope"
    );
    // Trimmed: the envelope times the trim.
    let (controller, mut fader, mut rig) = crate::tests::automation::rig(size as u32, 8, steady(0.5));
    controller.hold(Hold {
        volume: Held::Trim(0.5),
        ..Hold::default()
    });
    let mut trimmed = Vec::with_capacity(size);
    block(&mut rig, &mut fader, &Block::new(0, size as u32, RATE), &[(0, 0)], &mut trimmed);
    assert!(trimmed.iter().all(|v| (*v - unity * 0.25).abs() < 1e-7), "0.5 trimmed by 0.5");
}

/// Let go of, and the song left before it's back: there at once, with
/// nothing on the way past where it's going.
#[test]
fn a_glide_cut_short_is_back_at_once_and_never_past_it() {
    use crate::{Held, Hold};
    let size = 64;
    let (controller, mut fader, mut rig) = rig(size, 4, steady(1.0));
    let mut out = Vec::new();
    let mut at = Block::new(0, size, RATE);
    for (volume, return_frames) in [
        (Held::Free, 48_000),
        (Held::Value(0.25), 48_000),
        (Held::Free, 48_000),
        (Held::Free, 1),
    ] {
        controller.hold(Hold {
            volume,
            return_frames,
            ..Hold::default()
        });
        block(&mut rig, &mut fader, &at, &[(0, at.start as i64)], &mut out);
        at = at.next();
    }
    let unity = out[0];
    assert!(out.iter().all(|v| (-1e-7..=unity + 1e-7).contains(v)), "never past it");
    let last = &out[3 * size as usize + 1..];
    assert!(last.iter().all(|v| (*v - unity).abs() < 1e-7), "back at once: {last:?}");
}

/// The strip's own gain plays under its envelope whatever a hand does: a
/// release glides back to the two together, no step where it ends, and a
/// trim is of the two together.
#[test]
fn a_release_glides_back_to_the_envelope_through_the_strips_own_gain() {
    use crate::{Held, Hold};
    let (size, ret) = (128, 256);
    let lanes = || Lanes {
        volume_replaces: false,
        ..steady(0.8)
    };
    let (controller, mut fader, mut rig) = rig(size, 8, lanes());
    controller.follow(Settings { gain: 0.5, ..unity() });
    let mut out = Vec::new();
    let mut at = Block::new(0, size, RATE);
    for n in 0..8 {
        let volume = match n {
            2 | 3 => Held::Value(0.4),
            6 | 7 => Held::Trim(0.5),
            _ => Held::Free,
        };
        controller.hold(Hold {
            volume,
            return_frames: ret,
            ..Hold::default()
        });
        block(&mut rig, &mut fader, &at, &[(0, at.start as i64)], &mut out);
        at = at.next();
    }
    let trimmed = out.split_off(6 * size as usize);
    // Held at what it plays anyway: nothing moves, held, gliding or let go.
    assert!(out.iter().all(|v| (*v - LEVEL * 0.4).abs() < 1e-6), "{out:?}");
    assert!(trimmed.iter().all(|v| (*v - LEVEL * 0.2).abs() < 1e-6), "{trimmed:?}");
}

/// Stereo pan mixes one side into the other: a left-only signal through a
/// strip panned right at full width is REAPER's matrix (0.5 left, 0.25 right
/// at pan 0.5).
#[test]
fn stereo_pan_mixes_the_sides_as_reapers_matrix() {
    let settings = Settings {
        pan: 0.5,
        mode: mixer::PanMode::StereoPan,
        ..Settings::UNITY
    };
    let format = Format {
        max_frames: 64,
        channels: 2,
        events: 8,
    };
    let (_controller, mut fader) = StripFader::new(settings, RATE);
    let mut rig = Rig::new(&fader, &format);
    rig.clear_inputs(64);
    let input = rig.input::<audio::Audio>(0).unwrap();
    input.channel_mut(0).fill(1.0);
    input.channel_mut(1).fill(0.0);
    rig.run(&mut fader, &Block::new(0, 64, RATE));
    let out = rig.output::<audio::Audio>(0).unwrap();
    assert!(
        out.channel(0).iter().all(|s| *s == 0.5) && out.channel(1).iter().all(|s| *s == 0.25),
        "{:?} {:?}",
        &out.channel(0)[..2],
        &out.channel(1)[..2]
    );
}

/// A width envelope multiplies the knob's width: at the knob's full width,
/// an envelope at 0 makes the strip mono (each input half to each side).
#[test]
fn a_width_envelope_narrows_a_stereo_pan() {
    let settings = Settings {
        mode: mixer::PanMode::StereoPan,
        ..Settings::UNITY
    };
    let lanes = Lanes {
        width: Some(Lane {
            points: vec![Point::new(0.0, 0.0), Point::new(10.0, 0.0)],
            scaling: curve::Scaling::Amplitude,
        }),
        ..Lanes::default()
    };
    let gains = lanes.gains(&settings, 1.0, f64::from(crate::BLOCK_FRAMES) / 48_000.0);
    assert_eq!((gains.ll, gains.lr, gains.rl, gains.rr), (0.5, 0.5, 0.5, 0.5));
}

#[test]
fn manual_mute_reverses_continuously_whatever_the_block_split() {
    fn run(size: u32, automated: bool) -> Vec<f32> {
        let format = Format {
            max_frames: size,
            channels: 2,
            events: 8,
        };
        let (controller, mut fader) = StripFader::new(unity(), RATE);
        if automated {
            controller
                .play(Lanes {
                    volume: lane(&[(0., 1., Shape::Square)]),
                    ..Default::default()
                })
                .unwrap();
        }
        let mut rig = Rig::new(&fader, &format);
        let mut out = Vec::with_capacity(1024);
        for (end, muted) in [(128, false), (224, true), (352, false), (704, true), (1024, false)] {
            controller.follow(Settings { silent: muted, ..unity() });
            architect::rt::assert_no_alloc(|| {
                while out.len() < end {
                    let frames = size.min((end - out.len()) as u32);
                    rig.clear_inputs(frames);
                    rig.input::<Audio>(0).unwrap().channel_mut(0)[..frames as usize].fill(LEVEL);
                    rig.input::<Timeline>(1).unwrap().push(TimelineEvent {
                        offset: 0,
                        position: Samples(out.len() as i64),
                        playing: true,
                        bpm: 120.,
                        quarters_past: 0.,
                        metronome: false,
                        rate: 1.,
                        fraction: 0.,
                        looping: Default::default(),
                        meter: Default::default(),
                    });
                    rig.run(&mut fader, &Block::new(out.len() as u64, frames, RATE));
                    out.extend_from_slice(&rig.output::<Audio>(0).unwrap().channel(0)[..frames as usize]);
                }
            });
        }
        out
    }
    for automated in [false, true] {
        let expected = run(1024, automated);
        assert_eq!(expected[224], LEVEL * 0.5);
        assert_eq!(expected[320], LEVEL);
        assert!(expected[544..704].iter().all(|&v| v == 0.));
        assert_eq!(expected[896], LEVEL);
        for size in BLOCKS {
            assert_eq!(run(size, automated), expected);
        }
    }
}

#[test]
fn unmuting_by_hand_keeps_the_leads_mute() {
    use crate::{Held, Hold, Vca};
    for lead in [false, true] {
        let muted = lane(&[(0., 1., Shape::Linear)]);
        let lanes = Lanes {
            mute: muted.clone(),
            vca: lead.then_some(Vca {
                gain: 1.,
                lane: None,
                mute: muted,
            }),
            ..Default::default()
        };
        let (controller, mut fader, mut rig) = rig(256, 8, lanes);
        controller.hold(Hold {
            mute: Held::Value(0.),
            ..Default::default()
        });
        let mut out = Vec::with_capacity(256);
        block(&mut rig, &mut fader, &Block::new(0, 256, RATE), &[(0, 0)], &mut out);
        assert_eq!(out[255], if lead { 0. } else { LEVEL });
    }
}
