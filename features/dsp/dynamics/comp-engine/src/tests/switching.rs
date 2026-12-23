//! None of the controls the compressor gained clicks when it's moved while
//! it plays: in every style, as it opens and hard at work, in the measured
//! model, oversampled, over its bands in each phase.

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

/// Where a control goes, and how loud the tone is meanwhile.
struct Leg {
    /// `name` at `there`, or back.
    there: bool,
    blocks: usize,
    /// 1, or 0 for silence.
    level: f32,
}

const fn leg(there: bool, blocks: usize) -> Leg {
    Leg { there, blocks, level: 1.0 }
}

/// 100 Hz through a compressor set to `set`, `name` going to `there` and
/// back as `legs` say: what's heard on each side, and where each leg ends.
fn played(set: &[(&str, f64)], name: &str, there: f64, legs: &[Leg]) -> ([Vec<f32>; 2], Vec<usize>) {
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
    let mut ends = Vec::new();
    for leg in legs {
        let value = if leg.there { there } else { back };
        controller
            .set_index(at(name) as u32, comp::parameters()[at(name)].normalize(value))
            .expect("a compressor parameter");
        for _ in 0..leg.blocks {
            rig.clear_inputs(FRAMES);
            for (channel, level) in [0.4, 0.25].into_iter().enumerate() {
                for (k, sample) in rig.input::<Audio>(0).unwrap().channel_mut(channel).iter_mut().enumerate() {
                    *sample = leg.level * level * (std::f32::consts::TAU * ((start + k as u64) % 480) as f32 / 480.0).sin();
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
    (heard, ends)
}

/// The largest step while `name` stays put, at either place, and the
/// largest as it goes there and back; then as it's flicked there and back
/// faster than anything fades.
fn moved(set: &[(&str, f64)], name: &str, there: f64) -> (f32, f32) {
    // Off the tone's zero crossings: 7.5 blocks are a period.
    let mut legs = vec![leg(false, 452), leg(true, 451), leg(false, 450)];
    legs.extend((0..11).map(|flick| leg(flick % 2 == 0, 1 + flick % 3)));
    legs.push(leg(false, 100));
    let (heard, ends) = played(set, name, there, &legs);
    let worst = |from: usize, to: usize| jump(&heard[0][from..to]).max(jump(&heard[1][from..to]));
    let still = ends[..3].iter().map(|end| worst(end - 4_800, *end)).fold(0.0, f32::max);
    (still, worst(ends[0] - 4_800, heard[0].len()))
}

/// Each setup with each control, side by side; what `wrong` says of them.
fn over_all(wrong: impl Fn(&[(&str, f64)], &str, f64) -> Option<String> + Sync) -> Vec<String> {
    let (controls, wrong) = (controls(), &wrong);
    std::thread::scope(|scope| {
        let playing: Vec<_> = setups()
            .into_iter()
            .map(|(setup, set)| {
                let controls = &controls;
                scope.spawn(move || {
                    let of = |(name, there): &(String, f64)| Some(format!("{setup}, {name}: {}", wrong(&set, name, *there)?));
                    controls.iter().filter_map(of).collect::<Vec<_>>()
                })
            })
            .collect();
        playing.into_iter().flat_map(|setup| setup.join().expect("it plays")).collect()
    })
}

/// Every control it gained, and somewhere to move it to.
fn controls() -> Vec<(String, f64)> {
    [
        (id::AUTO_THRESHOLD, 1.0),
        (id::SC_LEVEL, 24.0),
        (id::CHARACTER_PLACE, 1.0),
        (id::WET_PAN, -1.0),
        (id::DRY_GAIN, 6.0),
        (id::DRY_PAN, 1.0),
        (id::PAN_MODE, 1.0),
        (id::INPUT_PAN, -1.0),
        (id::OUTPUT_LEVEL, 12.0),
        (id::OUTPUT_PAN, 1.0),
        (id::MIX_OVER, 1.0),
        ("scon_1", 0.0),
        ("scslope_1", 5.0),
    ]
    .map(|(name, there)| (name.to_owned(), there))
    .to_vec()
}

fn setups() -> Vec<(String, Vec<(&'static str, f64)>)> {
    // Nothing beside the wet signal at all.
    let alone = [(id::WET_PAN, 0.0), (id::DRY_GAIN, comp::DRY_OFF_DB)];
    let half = (id::MIX, 0.5);
    let la2a = comp::profiles::profile_index(comp::profiles::LA2A).expect("the LA-2A") as f64;
    let measured = [(id::PROFILE, la2a), (id::LA2A_PEAK_REDUCTION, 0.8), (id::LA2A_GAIN, 0.4)];
    let mut setups = vec![
        ("measured, as it opens".to_owned(), vec![(id::PROFILE, la2a)]),
        ("measured, at work".to_owned(), [&AT_WORK[..], &measured].concat()),
        ("measured, half".to_owned(), [&AT_WORK[..], &alone, &measured, &[half]].concat()),
        ("half of itself".to_owned(), [&AT_WORK[..], &alone, &[half]].concat()),
        ("oversampled".to_owned(), [&AT_WORK[..], &[(id::OVERSAMPLING, 1.0)]].concat()),
        (
            "oversampled, half".to_owned(),
            [&AT_WORK[..], &alone, &[half, (id::OVERSAMPLING, 1.0)]].concat(),
        ),
        ("mid only".to_owned(), [&AT_WORK[..], &[(id::LINK_MODE, 1.0)]].concat()),
    ];
    for (style, label) in comp::STYLE_LABELS.iter().enumerate() {
        let style = (id::STYLE, style as f64);
        setups.push((format!("{label}, as it opens"), vec![style]));
        setups.push((format!("{label}, at work"), [&AT_WORK[..], &[style]].concat()));
    }
    let ttm = (id::STYLE, f64::from(CompressionStyle::Ttm as u32));
    setups.push(("three-band style, half".to_owned(), [&AT_WORK[..], &alone, &[ttm, half]].concat()));
    setups.push((
        "three-band style, mid only".to_owned(),
        [&AT_WORK[..], &[ttm, (id::LINK_MODE, 1.0)]].concat(),
    ));
    // The gain follows its key at once.
    let quick = [(id::ATTACK, comp::MIN_ATTACK_MS), (id::RELEASE, comp::MIN_RELEASE_MS)];
    setups.push(("quick".to_owned(), [&AT_WORK[..], &quick].concat()));
    for phase in 0..3 {
        let phase = ("phase", f64::from(phase));
        setups.push((
            format!("bands, phase {}", phase.1),
            [&AT_WORK[..], &alone, BANDS, &[phase]].concat(),
        ));
        setups.push((format!("bands placed, phase {}", phase.1), [&AT_WORK[..], BANDS, &[phase]].concat()));
    }
    setups
}

#[test]
fn no_control_it_gained_clicks_or_allocates_when_moved() {
    let clicks = over_all(|set, name, there| {
        let (still, moving) = moved(set, name, there);
        (moving > 1.5 * still).then(|| format!("{moving:.4}, was {still:.4}"))
    });
    assert!(clicks.is_empty(), "{clicks:#?}");
}

/// A control moved away over a tone and back over silence brings none of
/// the tone back.
#[test]
fn no_control_it_gained_brings_an_old_sound_back_or_allocates() {
    let quiet = |there, blocks| Leg { there, blocks, level: 0.0 };
    let heard_again = over_all(|set, name, there| {
        [false, true].into_iter().find_map(|from| {
            let (heard, ends) = played(
                set,
                name,
                there,
                &[leg(from, 151), leg(!from, 151), quiet(!from, 750), quiet(from, 60)],
            );
            let loudest = heard
                .iter()
                .flat_map(|side| &side[ends[2]..])
                .fold(0.0, |peak: f32, x| peak.max(x.abs()));
            (loudest > 1e-4).then(|| format!("{loudest:.5}"))
        })
    });
    assert!(heard_again.is_empty(), "{heard_again:#?}");
}
