//! What a panel reads of the saturator while it plays.

use crate::{Saturation, SaturationProcessor, Values};
use audio::Audio;
use processor::{Format, Rig};
use time::{Block, SampleRate};

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 256;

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

fn hz(levels: &[f32]) -> f32 {
    let at = (0..levels.len()).max_by(|a, b| levels[*a].total_cmp(&levels[*b])).unwrap();
    20.0 * 1000_f32.powf(at as f32 / (crate::SPECTRUM_BINS - 1) as f32)
}

#[test]
fn a_reader_sees_the_bands_and_what_moves_them_and_nothing_is_measured_unread() {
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
    assert_eq!(feeds.len(), 2 + 6 + 4 * 6 + 3 * 8 + 50 + 12);

    // Unread for a second it stops; read again, it goes on.
    tone(&mut saturation, &mut rig, 60, 200, 0.05);
    tone(&mut saturation, &mut rig, 260, 60, 0.5);
    assert!(reader.read().band_input[2] < -20.0, "nothing measured since");
    tone(&mut saturation, &mut rig, 320, 60, 0.5);
    assert!((reader.read().band_input[2] + 6.0).abs() < 2.0);
}

#[test]
fn without_bands_only_the_spectra_move() {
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
