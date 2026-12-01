//! A strip's fader, called by hand: its automation is played on the frame,
//! whatever the block size. A volume ramp from 0 to -12 dB over a second
//! is the curve sample for sample at blocks of 32 to 1024 frames; a step
//! lands on its frame; a mute envelope mutes from its frame; trim-read
//! trims the fader and read replaces it; a pan envelope adds to the knob;
//! stopped, the value at the playhead plays; with no envelope it's the
//! strip's mix; and nothing is allocated, new envelopes included.

use audio::Audio;
use automation::{Point, Shape};
use processor::{Format, Rig};
use strip_fader::{Lane, Lanes, Settings, StripFader};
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
                metronome: false,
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
    })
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
    // Full until 0.5 s, then a quarter: frame 24,000.
    let lanes = Lanes {
        volume: lane(&[(0.0, 1.0, Shape::Square), (0.5, 0.25, Shape::Linear)]),
        volume_replaces: true,
        ..Lanes::default()
    };
    for size in BLOCKS {
        let [left, _] = play(unity(), lanes.clone(), size, 30_000, None);
        assert_eq!(left[23_999], LEVEL, "blocks of {size}: still full the frame before");
        assert_eq!(left[24_000], LEVEL * 0.25, "blocks of {size}: a quarter on the frame");
        assert!(left[..24_000].iter().all(|s| *s == LEVEL) && left[24_000..].iter().all(|s| *s == LEVEL * 0.25));
    }
}

#[test]
fn a_mute_envelope_mutes_from_its_frame() {
    let lanes = Lanes {
        mute: lane(&[(0.0, 0.0, Shape::Square), (0.25, 1.0, Shape::Linear)]),
        ..Lanes::default()
    };
    let [left, _] = play(unity(), lanes, 333, 24_000, None);
    assert!(left[..12_000].iter().all(|s| *s == LEVEL));
    assert!(left[12_000..].iter().all(|s| *s == 0.0));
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
        silent: false,
    };
    let mix = settings.mix();
    let [left, right] = play(settings, Lanes::default(), 480, 2_000, None);
    assert!(left.iter().all(|s| *s == LEVEL * mix.left) && right.iter().all(|s| *s == LEVEL * mix.right));
}
