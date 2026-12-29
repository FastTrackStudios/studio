//! What a panel reads of the saturator while it plays.

use crate::{Saturation, SaturationController, SaturationProcessor, Values};
use audio::Audio;
use processor::{Format, Rig};
use time::{Block, SampleRate};

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 256;
/// Blocks enough for a look at the readings to have run out, and one more
/// with nobody looking.
const PAST_A_LOOK: u64 = (dsp_core::audio::watched::look_frames(48_000.0) / FRAMES + 2) as u64;

fn with(set: &[(&str, f64)]) -> Values {
    let mut values = Values::default();
    for (name, value) in set {
        values.0[saturation::position(name).unwrap_or_else(|| panic!("{name}"))] = *value;
    }
    values
}

fn rig(saturation: &SaturationProcessor) -> Rig {
    let format = Format {
        max_frames: FRAMES,
        channels: 2,
        events: 8,
    };
    Rig::new(saturation, &format)
}

fn tone(saturation: &mut SaturationProcessor, rig: &mut Rig, from: u64, blocks: u64, level: f32) {
    for n in from..from + blocks {
        rig.clear_inputs(FRAMES);
        for channel in 0..2 {
            for (i, sample) in rig.input::<Audio>(0).unwrap().channel_mut(channel).iter_mut().enumerate() {
                let at = n * u64::from(FRAMES) + i as u64;
                *sample = level * (std::f32::consts::TAU * 1_000.0 * at as f32 / 48_000.0).sin();
            }
        }
        let block = Block::new(n * u64::from(FRAMES), FRAMES, RATE);
        architect::rt::assert_no_alloc(|| rig.run(saturation, &block));
    }
}

fn silent(levels: &[f32]) -> bool {
    levels.iter().all(|db| *db < -100.0)
}

fn hz(levels: &[f32]) -> f32 {
    let at = (0..levels.len()).max_by(|a, b| levels[*a].total_cmp(&levels[*b])).unwrap();
    20.0 * 1000_f32.powf(at as f32 / (levels.len() - 1) as f32)
}

#[test]
fn a_reader_sees_the_bands_and_what_moves_them_and_nothing_allocates() {
    use saturation::multiband::ModTarget;
    let targets = saturation::multiband::ModTarget::COUNT;
    let target = (0..targets).find(|at| ModTarget::from_index(*at) != ModTarget::None).unwrap();
    // Three bands, the tone in the third; an LFO, a follower and a pad.
    let values = with(&[
        ("mb_enabled", 1.0),
        ("mb_band_count", 2.0),
        ("mb_drive_3", 0.5),
        ("mb_dynamics_3", -1.0),
        ("mod_kind_1", 0.0),
        ("mod_sync_1", 0.0),
        ("mod_rate_1", 1.0),
        ("mod_kind_2", 2.0),
        ("mod_mode_2", 0.0),
        ("mod_src_1", 1.0),
        ("mod_target_1", target as f64),
        ("mod_depth_1", 0.5),
        ("pad_X_1", 0.75),
    ]);
    let (controller, mut saturation) = Saturation::with_values(values, RATE, FRAMES);
    let reader = controller.reader();
    let mut rig = rig(&saturation);
    let _primed = reader.read();
    tone(&mut saturation, &mut rig, 0, 60, 0.05);
    let seen = reader.read();
    for levels in [&seen.input, &seen.output, &seen.bands[2]] {
        assert!((hz(levels) / 1_000.0 - 1.0).abs() < 0.06, "{}", hz(levels));
    }
    assert!(seen.bands[4].iter().all(|db| *db < -100.0), "not one of the three");
    assert!((seen.band_input[2] + 26.0).abs() < 2.0, "{:?}", seen.band_input);
    assert!(seen.band_dynamics[2] < -3.0, "expanded: {:?}", seen.band_dynamics);
    assert!(seen.band_drive[2] > 0.0);
    assert!(
        seen.phases[0] > 0.1 && seen.phases[0] < 0.6,
        "a third of a second at 1 Hz: {}",
        seen.phases[0]
    );
    assert!((seen.heard[1] + 26.0).abs() < 7.0, "what the follower hears: {:?}", seen.heard);
    assert!(seen.sources[1] > 0.0);
    assert_eq!(seen.axes[0], 0.5, "bipolar: three quarters across is half way right");
    assert!(seen.slots[0] != 0.0, "its slot moves");
    let feeds = seen.feeds();
    assert_eq!(feeds.len(), 2 + 6 + 4 * 6 + 3 * 8 + 50 + 12 + 7 * 3);

    // Unread for longer than a look lasts it stops; read again, it goes on.
    tone(&mut saturation, &mut rig, 60, PAST_A_LOOK, 0.05);
    let after = 60 + PAST_A_LOOK;
    tone(&mut saturation, &mut rig, after, 60, 0.5);
    assert!(reader.read().band_input[2] < -20.0, "nothing measured since");
    tone(&mut saturation, &mut rig, after + 60, 60, 0.5);
    assert!((reader.read().band_input[2] + 6.0).abs() < 2.0);
}

#[test]
fn without_bands_only_the_spectra_move_and_nothing_allocates() {
    let (controller, mut saturation) = Saturation::with_values(Values::default(), RATE, FRAMES);
    let reader = controller.reader();
    let mut rig = rig(&saturation);
    let _primed = reader.read();
    tone(&mut saturation, &mut rig, 0, 40, 0.25);
    let seen = reader.read();
    assert!((hz(&seen.output) / 1_000.0 - 1.0).abs() < 0.06);
    assert_eq!(seen.sources, [0.0; 8]);
    assert_eq!(seen.band_drive, [0.0; 6]);
}

fn set(controller: &SaturationController, name: &str, value: f64) {
    let at = saturation::position(name).unwrap_or_else(|| panic!("{name}"));
    let value = saturation::parameters()[at].normalize(value);
    controller.set_index(at as u32, value).unwrap();
}

/// Three bands, the tone in the third, which a follower hears.
const THREE: &[(&str, f64)] = &[
    ("mb_enabled", 1.0),
    ("mb_band_count", 2.0),
    ("mb_drive_3", 0.5),
    ("mod_kind_1", 2.0),
    ("mod_mode_1", 0.0),
];

#[test]
fn a_panel_opened_again_sees_nothing_from_the_last_time_and_nothing_allocates() {
    let (controller, mut saturation) = Saturation::with_values(with(THREE), RATE, FRAMES);
    let reader = controller.reader();
    let mut rig = rig(&saturation);
    let first = reader.read();
    tone(&mut saturation, &mut rig, 0, 60, 0.5);
    assert!(!silent(&reader.read().bands[2]));
    // Closed for longer than a look lasts.
    tone(&mut saturation, &mut rig, 60, PAST_A_LOOK, 0.5);
    let after = 60 + PAST_A_LOOK;
    assert_eq!(reader.read(), first, "the first look finds nothing");
    // One block on, what's drawn is of that block alone.
    tone(&mut saturation, &mut rig, after, 1, 0.0);
    let seen = reader.read();
    assert!(silent(&seen.input), "the tone from before it closed");
    tone(&mut saturation, &mut rig, after + 1, 60, 0.5);
    assert!((hz(&reader.read().bands[2]) / 1_000.0 - 1.0).abs() < 0.06);
}

#[test]
fn bands_taken_away_leave_no_reading_and_nothing_allocates() {
    let (controller, mut saturation) = Saturation::with_values(with(THREE), RATE, FRAMES);
    let reader = controller.reader();
    let mut rig = rig(&saturation);
    let _primed = reader.read();
    tone(&mut saturation, &mut rig, 0, 60, 0.5);
    let seen = reader.read();
    assert!(!silent(&seen.bands[2]) && seen.heard[0] > -20.0);

    // Two bands: the third goes quiet, and the second has the tone.
    set(&controller, "mb_band_count", 1.0);
    tone(&mut saturation, &mut rig, 60, 60, 0.5);
    let seen = reader.read();
    assert!(silent(&seen.bands[2]), "the third band's from before");
    assert_eq!((seen.band_drive[2], seen.band_dynamics[2]), (0.0, 0.0));
    assert!(seen.band_input[2] < -100.0);
    assert!(!silent(&seen.bands[1]));

    // None, then again over silence.
    set(&controller, "mb_enabled", 0.0);
    tone(&mut saturation, &mut rig, 120, 20, 0.5);
    let seen = reader.read();
    assert!(seen.bands.iter().all(|band| silent(band)));
    assert!(seen.heard[0] < -100.0 && seen.band_input[1] < -100.0);
    assert!(!silent(&seen.output));
    set(&controller, "mb_enabled", 1.0);
    tone(&mut saturation, &mut rig, 140, 1, 0.0);
    let seen = reader.read();
    assert!(seen.bands.iter().all(|band| silent(band)), "the bands' from before");
    assert!(seen.heard[0] < -100.0, "{}", seen.heard[0]);
}

#[test]
fn the_spectra_tell_the_same_tone_at_any_rate() {
    for hertz in [44_100, 96_000, 192_000] {
        let rate = SampleRate::constant(hertz);
        let (controller, mut saturation) = Saturation::with_values(with(THREE), rate, FRAMES);
        let reader = controller.reader();
        let mut rig = rig(&saturation);
        let _primed = reader.read();
        // Longer than the crossovers take to settle, shorter than a look.
        for n in 0..u64::from(hertz / FRAMES / 2) {
            rig.clear_inputs(FRAMES);
            for channel in 0..2 {
                for (i, sample) in rig.input::<Audio>(0).unwrap().channel_mut(channel).iter_mut().enumerate() {
                    let at = (n * u64::from(FRAMES) + i as u64) as f64;
                    *sample = 0.25 * (std::f64::consts::TAU * 1_000.0 * at / f64::from(hertz)).sin() as f32;
                }
            }
            rig.run(&mut saturation, &Block::new(n * u64::from(FRAMES), FRAMES, rate));
        }
        let seen = reader.read();
        for levels in [&seen.input, &seen.output, &seen.bands[2]] {
            assert!((hz(levels) / 1_000.0 - 1.0).abs() < 0.06, "{} at {hertz}", hz(levels));
        }
        let loudest = seen.input.iter().copied().fold(f32::MIN, f32::max);
        assert!((loudest + 12.0).abs() < 1.6, "{loudest} dB at {hertz}");
    }
}

#[test]
fn an_endless_sample_reads_as_a_number() {
    let (controller, mut saturation) = Saturation::with_values(with(THREE), RATE, FRAMES);
    let reader = controller.reader();
    let mut rig = rig(&saturation);
    let _primed = reader.read();
    tone(&mut saturation, &mut rig, 0, 60, 0.5);
    tone(&mut saturation, &mut rig, 60, 1, f32::INFINITY);
    let feeds = reader.read().feeds();
    let endless: Vec<_> = feeds.iter().filter(|(_, values)| values.iter().any(|x| !x.is_finite())).collect();
    assert!(endless.is_empty(), "{endless:?}");
}

#[test]
fn the_curve_is_the_one_playing_and_the_sound_reaches_along_it() {
    let hot = with(&[("drive", 1.0)]);
    let (controller, mut saturation) = Saturation::with_values(hot, RATE, FRAMES);
    let reader = controller.reader();
    let mut rig = rig(&saturation);
    let _primed = reader.read();
    tone(&mut saturation, &mut rig, 0, 40, 0.5);
    let seen = reader.read().shape;
    let [reach, low, high] = seen.reach;
    assert!((reach - 0.5).abs() < 0.01, "half way: {reach}");
    let at = |x: f32| seen.transfer[((x + 1.0) * 0.5 * (crate::TRANSFER_POINTS - 1) as f32) as usize];
    assert!((low - at(-0.5)).abs() < 0.01 && (high - at(0.5)).abs() < 0.01, "on the curve");
    // One side of the circuit gives way before the other, so each is
    // measured against its own end.
    let bent = |shape: &crate::Shape| shape.reach[2] / shape.transfer[crate::TRANSFER_POINTS - 1];
    assert!(bent(&seen) > 0.75, "a hard drive bends it: {}", bent(&seen));
    let furthest = seen.transfer.iter().fold(0.0_f32, |far, y| far.max(y.abs()));
    assert!((furthest - 1.0).abs() < 1e-3);
    assert!(seen.harmonics.iter().any(|h| *h > 0.5), "{:?}", seen.harmonics);
    assert!(seen.harmonics.iter().all(|h| (0.0..=1.0).contains(h)));

    // Quieter, it stays where the curve is straighter; undriven, it bends less.
    tone(&mut saturation, &mut rig, 40, 120, 0.005);
    let quiet = reader.read().shape;
    assert_eq!(quiet.transfer, seen.transfer, "the same curve");
    assert!(
        quiet.reach[0] < 0.02 && quiet.harmonics[1] < seen.harmonics[1],
        "{:?} {:?} against {:?}",
        quiet.reach,
        quiet.harmonics,
        seen.harmonics
    );
    set(&controller, "drive", 0.0);
    tone(&mut saturation, &mut rig, 160, 60, 0.5);
    let clean = reader.read().shape;
    assert!(bent(&clean) < bent(&seen) && clean.harmonics[1] < seen.harmonics[1]);
}

#[test]
fn each_band_has_its_own_curve_and_every_profile_and_style_has_one() {
    let (controller, mut saturation) = Saturation::with_values(with(THREE), RATE, FRAMES);
    let reader = controller.reader();
    let mut rig = rig(&saturation);
    let _primed = reader.read();
    tone(&mut saturation, &mut rig, 0, 60, 0.5);
    let seen = reader.read();
    assert_eq!(seen.shape, crate::Shape::straight(), "the circuit isn't playing");
    assert_ne!(seen.band_shapes[2].transfer, seen.band_shapes[3].transfer);
    assert_eq!(seen.band_shapes[3], crate::Shape::straight(), "no fourth band");
    assert!(seen.band_shapes[2].reach[0] > 0.3 && seen.band_shapes[0].reach[0] < 0.1);

    let mut from = 60;
    let mut check = |name: &str, count: usize, of: fn(&crate::Readings) -> crate::Shape| {
        for at in 0..count {
            set(&controller, name, at as f64);
            tone(&mut saturation, &mut rig, from, 8, 0.5);
            from += 8;
            let shape = of(&reader.read());
            assert!(shape.transfer.iter().all(|y| y.is_finite() && y.abs() <= 1.001), "{name} {at}");
            assert!(
                shape.transfer[64] - shape.transfer[0] > 0.2,
                "{name} {at} is flat: {:?}",
                shape.transfer
            );
        }
    };
    check("mb_style_3", saturation::STYLES.len(), |seen| seen.band_shapes[2]);
    set(&controller, "mb_enabled", 0.0);
    check("profile", saturation::profiles::PROFILES.len(), |seen| seen.shape);
}
