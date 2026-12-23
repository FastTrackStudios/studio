//! None of the controls the compressor gained clicks when it's moved while
//! it plays: with its own drive, in the three-band style, over its bands.

use crate::{Comp, Values};
use audio::Audio;
use comp::{CompressionStyle, id};
use processor::{Format, Rig};
use time::{Block, SampleRate};

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 64;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

/// Working hard, driven, every balance off its middle, and a key EQ that
/// takes most of the tone out: what a switch turns on or off is heard.
const AT_WORK: [(&str, f64); 14] = [
    (id::THRESHOLD, -30.0),
    (id::RATIO, 4.0),
    (id::ATTACK, 5.0),
    (id::RELEASE, 50.0),
    (id::DRIVE, 0.6),
    (id::CHARACTER, 1.0),
    (id::WET_PAN, 0.6),
    (id::DRY_GAIN, -12.0),
    (id::DRY_PAN, -0.4),
    (id::INPUT_PAN, 0.3),
    (id::OUTPUT_PAN, -0.5),
    ("scshape_1", 3.0),
    ("scfreq_1", 150.0),
    ("scq_1", 0.707),
];

/// Three bands, the lowest two at work.
const BANDS: &[(&str, f64)] = &[
    ("bands", 2.0),
    ("split_1", 80.0),
    ("split_2", 1_000.0),
    ("mb_threshold_1", -40.0),
    ("mb_threshold_2", -30.0),
];

/// The largest step between two samples.
fn jump(heard: &[f32]) -> f32 {
    heard.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0, f32::max)
}

/// 100 Hz through a compressor set to `set`, `name` going to `there` and
/// back: the largest step while it stays put, at either place, and the
/// largest as it moves.
fn moved(set: &[(&str, f64)], name: &str, there: f64) -> (f32, f32) {
    let at = |name: &str| comp::position(name).unwrap_or_else(|| panic!("{name}"));
    let mut values = Values::default();
    for (name, value) in set.iter().copied().chain([(name, there)]) {
        let there = &comp::parameters()[at(name)];
        let back = there.plain(there.normalize(value));
        assert!((back - value).abs() < 1e-3, "{name} can't be {value}: {back}");
    }
    for (name, value) in set {
        values.0[at(name)] = *value;
    }
    let (controller, mut comp) = Comp::with_values(values, RATE, FRAMES);
    let mut rig = Rig::new(&comp, &FORMAT);
    let back = values.0[at(name)];
    let (mut heard, mut start) = ([Vec::new(), Vec::new()], 0_u64);
    // Off the tone's zero crossings: 7.5 blocks are a period.
    let legs = [(back, 1_202), (there, 1_201), (back, 1_200)];
    let mut ends = Vec::new();
    for (value, blocks) in legs {
        controller
            .set_index(at(name) as u32, comp::parameters()[at(name)].normalize(value))
            .expect("a compressor parameter");
        for _ in 0..blocks {
            rig.clear_inputs(FRAMES);
            for (channel, level) in [0.4, 0.25].into_iter().enumerate() {
                for (k, sample) in rig.input::<Audio>(0).unwrap().channel_mut(channel).iter_mut().enumerate() {
                    *sample = level * (std::f32::consts::TAU * ((start + k as u64) % 480) as f32 / 480.0).sin();
                }
            }
            architect::rt::assert_no_alloc(|| rig.run(&mut comp, &Block::new(start, FRAMES, RATE)));
            for (channel, heard) in heard.iter_mut().enumerate() {
                heard.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(channel));
            }
            start += u64::from(FRAMES);
        }
        ends.push(heard[0].len());
    }
    let worst = |from: usize, to: usize| jump(&heard[0][from..to]).max(jump(&heard[1][from..to]));
    let still = ends.iter().map(|end| worst(end - 4_800, *end)).fold(0.0, f32::max);
    (still, worst(ends[0] - 4_800, ends[2]))
}

#[test]
fn no_control_it_gained_clicks_when_moved() {
    let controls = [
        (id::AUTO_THRESHOLD.to_owned(), 1.0),
        (id::SC_LEVEL.to_owned(), 24.0),
        (id::CHARACTER_PLACE.to_owned(), 1.0),
        (id::WET_PAN.to_owned(), -1.0),
        (id::DRY_GAIN.to_owned(), 6.0),
        (id::DRY_PAN.to_owned(), 1.0),
        (id::PAN_MODE.to_owned(), 1.0),
        (id::INPUT_PAN.to_owned(), -1.0),
        (id::OUTPUT_LEVEL.to_owned(), 12.0),
        (id::OUTPUT_PAN.to_owned(), 1.0),
        (id::MIX_OVER.to_owned(), 1.0),
        ("scon_1".to_owned(), 0.0),
        ("scslope_1".to_owned(), 5.0),
    ];
    // From nothing beside the wet signal at all, too.
    let alone = [(id::WET_PAN, 0.0), (id::DRY_GAIN, comp::DRY_OFF_DB)];
    let ttm = CompressionStyle::Ttm as u32;
    let ttm = (id::STYLE, f64::from(ttm));
    let half = (id::MIX, 0.5);
    let setups: [(&str, Vec<(&str, f64)>); 6] = [
        ("driven", AT_WORK.to_vec()),
        ("three-band style", [&AT_WORK[..], &[ttm]].concat()),
        ("alone", [&AT_WORK[..], &alone].concat()),
        ("half its style", [&AT_WORK[..], &alone, &[ttm, half]].concat()),
        ("half of itself", [&AT_WORK[..], &alone, &[half]].concat()),
        ("over bands", [&AT_WORK[..], &alone, BANDS].concat()),
    ];
    let mut clicks = Vec::new();
    for (setup, set) in &setups {
        for (name, there) in &controls {
            let (still, moving) = moved(set, name, *there);
            println!("{setup:<18}{name:<12}{still:.4} still, {moving:.4} moving");
            if moving > 1.5 * still {
                clicks.push(format!("{setup}, {name}: {moving:.4}, was {still:.4}"));
            }
        }
    }
    assert!(clicks.is_empty(), "{clicks:#?}");
}
