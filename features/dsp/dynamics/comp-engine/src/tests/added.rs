//! What the compressor gained after its bands: each opens on what it did
//! before, and does what it says when it's moved; and what a panel reads.

use crate::{Comp, CompController, CompProcessor, Values};
use audio::Audio;
use comp::id;
use processor::{Format, Processor, Rig};
use time::{Block, SampleRate};

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 256;
/// Blocks enough for a look at the readings to have run out, and one more
/// with nobody looking.
const PAST_A_LOOK: u64 = (dsp_core::audio::watched::look_frames(48_000.0) / FRAMES + 2) as u64;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

/// A tone going through a compressor, one per side.
struct Playing {
    controller: CompController,
    comp: CompProcessor,
    rig: Rig,
    at: u64,
}

impl Playing {
    fn new(set: &[(&str, f64)]) -> Self {
        let mut values = Values::default();
        for (name, value) in set {
            values.0[comp::position(name).unwrap_or_else(|| panic!("{name}"))] = *value;
        }
        let (controller, comp) = Comp::with_values(values, RATE, FRAMES);
        let rig = Rig::new(&comp, &FORMAT);
        Self {
            controller,
            comp,
            rig,
            at: 0,
        }
    }

    /// `blocks` more of tones at `hz` and `level` a side: the last block's
    /// peaks, dB.
    fn tone(&mut self, blocks: u64, hz: f32, level: [f32; 2]) -> [f32; 2] {
        for _ in 0..blocks {
            self.rig.clear_inputs(FRAMES);
            for (channel, level) in level.iter().enumerate() {
                for (i, sample) in self.rig.input::<Audio>(0).unwrap().channel_mut(channel).iter_mut().enumerate() {
                    let at = self.at * u64::from(FRAMES) + i as u64;
                    *sample = level * (std::f32::consts::TAU * hz * at as f32 / 48_000.0).sin();
                }
            }
            let block = Block::new(self.at * u64::from(FRAMES), FRAMES, RATE);
            architect::rt::assert_no_alloc(|| self.rig.run(&mut self.comp, &block));
            self.at += 1;
        }
        self.peaks()
    }

    fn sides(&mut self) -> [Vec<f32>; 2] {
        let out = self.rig.output::<Audio>(0).unwrap();
        [out.channel(0).to_vec(), out.channel(1).to_vec()]
    }

    fn peaks(&mut self) -> [f32; 2] {
        self.sides()
            .map(|side| 20.0 * side.iter().fold(1e-6_f32, |peak, x| peak.max(x.abs())).log10())
    }
}

fn near(a: f32, b: f32, within: f32) {
    assert!((a - b).abs() <= within, "{a} isn't {b}");
}

/// No threshold crossed: only the levels around the gain stage are heard.
const OPEN: [(&str, f64); 2] = [(id::THRESHOLD, 0.0), (id::RATIO, 1.0)];

fn open(set: &[(&str, f64)]) -> [f32; 2] {
    Playing::new(&[&OPEN[..], set].concat()).tone(40, 1_000.0, [0.25, 0.125])
}

#[test]
fn levels_and_balances_sit_around_the_gain_stage() {
    let [left, right] = open(&[]);
    near(left, -12.04, 0.05);
    near(right, -18.06, 0.05);
    near(open(&[(id::OUTPUT_LEVEL, 6.0)])[0], left + 6.0, 0.05);
    // Halfway right: the left at half, the right untouched.
    for pan in [id::INPUT_PAN, id::WET_PAN, id::OUTPUT_PAN] {
        let panned = open(&[(pan, 0.5)]);
        near(panned[0], left - 6.02, 0.05);
        near(panned[1], right, 0.05);
    }
    // The dry signal beside the wet: twice the sound, then on one side.
    near(open(&[(id::DRY_GAIN, 0.0)])[0], left + 6.02, 0.05);
    let dry_right = open(&[(id::DRY_GAIN, 0.0), (id::DRY_PAN, 1.0)]);
    near(dry_right[0], left, 0.05);
    near(dry_right[1], right + 6.02, 0.05);
    // Of the mid alone: both sides the same.
    let mid = open(&[(id::OUTPUT_PAN, -1.0), (id::PAN_MODE, 1.0)]);
    near(mid[0], 20.0 * 0.1875_f32.log10(), 0.05);
    near(mid[1], mid[0], 1e-3);
}

const HARD: [(&str, f64); 4] = [(id::THRESHOLD, -30.0), (id::RATIO, 2.0), (id::KNEE, 0.0), (id::RELEASE, 300.0)];

#[test]
fn a_mix_of_two_hundred_percent_doubles_what_the_compressor_does() {
    let play = |set: &[(&str, f64)]| {
        let mut playing = Playing::new(&[&HARD[..], set].concat());
        playing.tone(200, 1_000.0, [0.25, 0.25]);
        playing.sides()[0].clone()
    };
    for more in [
        &[][..],
        &[(id::OVERSAMPLING, 1.0)],
        &[("bands", 1.0), ("phase", 0.0), ("mb_threshold_2", -25.0)],
    ] {
        let dry = play(&[more, &[(id::MIX, 0.0)]].concat());
        let wet = play(more);
        let over = play(&[more, &[(id::MIX_OVER, 1.0)]].concat());
        // A band's own settings and mix hold at any mix.
        let worst = (0..dry.len())
            .map(|i| (over[i] - (2.0 * wet[i] - dry[i])).abs())
            .fold(0.0, f32::max);
        assert!(wet.iter().zip(&dry).any(|(a, b)| (a - b).abs() > 0.01), "it compressed");
        assert!(worst < 2e-3, "{worst} off with {more:?}");
    }
    let peak_of = |level: f32| 20.0 * level.log10();
    // Shelves up to 100 %, the bands summed past it: well inside a band the
    // two agree.
    let peak = |over: f64| {
        let set = [("bands", 1.0), ("mb_threshold_2", -20.0), ("mb_ratio_2", 2.0), (id::MIX_OVER, over)];
        Playing::new(&set).tone(200, 3_000.0, [0.25; 2])[0]
    };
    let once = peak(0.0);
    near(once, -16.0, 0.6);
    // What's left of the tone after the difference is taken twice.
    let left = 2.0 * 10_f32.powf((once - peak_of(0.25)) / 20.0) - 1.0;
    near(peak(1.0), peak_of(0.25 * left), 0.3);
}

#[test]
fn an_automatic_threshold_lies_as_far_from_the_program_whatever_its_level() {
    let reduction = |level: f32, auto: f64| {
        let mut playing = Playing::new(&[&HARD[..], &[(id::AUTO_THRESHOLD, auto)]].concat());
        playing.tone(188 * 12, 1_000.0, [level; 2]);
        playing.controller.meters().readings().gr_db
    };
    let (loud, quiet) = (0.5, 0.05);
    assert!(reduction(loud, 0.0) - reduction(quiet, 0.0) > 6.0, "as set, by level");
    let (at_loud, at_quiet) = (reduction(loud, 1.0), reduction(quiet, 1.0));
    near(at_loud, at_quiet, 0.3);
    // The program's own level is where the threshold is set against -18.
    let reference = 10_f32.powf(-18.0 / 20.0) * std::f32::consts::SQRT_2;
    near(reduction(reference, 1.0), reduction(reference, 0.0), 0.2);
}

/// Switched off and on again, or played over after bands or the measured
/// model, it hears the program it finds, not the one it left.
#[test]
fn an_automatic_threshold_switched_on_again_starts_over() {
    let la2a = comp::profiles::profile_index(comp::profiles::LA2A).unwrap() as f64;
    let mut playing = Playing::new(&[&HARD[..], &[(id::AUTO_THRESHOLD, 1.0)]].concat());
    let reader = playing.controller.reader();
    let set = |playing: &Playing, name: &str, value: f64| {
        let at = comp::position(name).unwrap();
        playing
            .controller
            .set_index(at as u32, comp::parameters()[at].normalize(value))
            .unwrap();
    };
    for (name, away, back) in [(id::AUTO_THRESHOLD, 0.0, 1.0), (id::PROFILE, la2a, 0.0), ("bands", 1.0, 0.0)] {
        playing.tone(188 * 10, 1_000.0, [0.5; 2]);
        let _primed = reader.read();
        playing.tone(4, 1_000.0, [0.5; 2]);
        let loud = reader.read().threshold;
        assert!(loud > -22.0, "{name}: it lies high over a loud program: {loud}");
        set(&playing, name, away);
        playing.tone(188 * 2, 1_000.0, [0.5; 2]);
        set(&playing, name, back);
        // A second of quiet sound: the loud program would still weigh on it.
        playing.tone(188, 1_000.0, [0.02; 2]);
        let _primed = reader.read();
        playing.tone(4, 1_000.0, [0.02; 2]);
        let quiet = reader.read().threshold;
        assert!(quiet < -36.0, "{name}: {quiet}");
    }
}

/// One sample that is no number, or endless, doesn't stay in the average.
#[test]
fn an_automatic_threshold_survives_a_broken_sample() {
    use dynamics_dsp::comp::{CompressorConfig, Model, ProCControls, ProcessSpec};
    for broken in [f64::NAN, f64::INFINITY, 1e200] {
        let controls = ProCControls {
            auto_threshold: true,
            ..ProCControls::default()
        };
        let spec = ProcessSpec::new(48_000.0, 64).unwrap();
        let mut comp = CompressorConfig::new(Model::ProC(controls)).prepare(spec).unwrap().processor();
        for i in 0..48_000 {
            let x = 0.2 * (f64::from(i) * 0.1).sin();
            let key = if i == 9_000 { broken } else { x };
            let _ = comp.process_frame_with_sidechain([x; 2], [key; 2]);
        }
        let threshold = comp.threshold_db();
        assert!((-40.0..0.0).contains(&threshold), "{broken}: {threshold}");
    }
}

#[test]
fn the_key_has_a_level_and_its_bands_a_switch_and_a_slope() {
    let reduction = |hz: f32, set: &[(&str, f64)]| {
        let mut playing = Playing::new(&[&HARD[..], set].concat());
        playing.tone(200, hz, [0.25; 2]);
        playing.controller.meters().readings().gr_db
    };
    let flat = reduction(1_000.0, &[]);
    // 2:1: 6 dB more key, 3 dB more reduction.
    near(reduction(1_000.0, &[(id::SC_LEVEL, 6.0)]), flat + 3.0, 0.3);
    let cut = [("scshape_1", 3.0), ("scfreq_1", 1_000.0)];
    let at = |more: &[(&str, f64)]| reduction(500.0, &[&cut[..], more].concat());
    let gentle = at(&[]);
    assert!(gentle < reduction(500.0, &[]) - 5.0, "the cut is heard");
    let steep = at(&[("scslope_1", 1.0)]);
    assert!(steep < gentle - 2.0, "steeper at 24 dB/oct: {steep}, {gentle}");
    near(at(&[("scon_1", 0.0)]), reduction(500.0, &[]), 1e-3);
    // The measured model hears its key through the same bands.
    let la2a = comp::profiles::profile_index(comp::profiles::LA2A).unwrap() as f64;
    let model = |set: &[(&str, f64)]| reduction(250.0, &[&[(id::PROFILE, la2a), (id::LA2A_PEAK_REDUCTION, 0.8)][..], set].concat());
    assert!(model(&[&cut[..], &[("scslope_1", 5.0)]].concat()) < model(&[]) - 3.0);
}

/// Drive first: the quiet tail of a compressed tone keeps the drive's
/// colour, and turning the makeup up doesn't drive it harder.
#[test]
fn the_drive_sits_after_the_gain_stage_or_before_it() {
    let square = |set: &[(&str, f64)]| {
        let mut playing = Playing::new(&[&OPEN[..], &[(id::DRIVE, 0.5)], set].concat());
        let peak = playing.tone(40, 1_000.0, [0.25; 2])[0];
        let side = &playing.sides()[0];
        let rms = 10.0 * (side.iter().map(|x| x * x).sum::<f32>() / side.len() as f32).log10();
        peak - rms
    };
    let crest = |place: f64, makeup: f64| square(&[(id::CHARACTER_PLACE, place), (id::MAKEUP, makeup)]);
    assert!(crest(0.0, 0.0) - crest(0.0, 18.0) > 0.5, "after it, the makeup drives it");
    near(crest(1.0, 0.0), crest(1.0, 18.0), 0.02);
    // The style that splits in three plays its drive first too, in the clear at 0 %.
    let three = comp::CompressionStyle::Ttm.id();
    let mut clean = Playing::new(&[
        (id::STYLE, f64::from(three)),
        (id::DRIVE, 1.0),
        (id::CHARACTER_PLACE, 1.0),
        (id::MIX, 0.0),
    ]);
    near(clean.tone(40, 1_000.0, [0.25; 2])[0], -12.04, 0.05);
}

#[test]
fn a_reader_sees_the_key_the_loudness_and_the_bands_allocating_nothing() {
    let cut = [("scshape_1", 3.0), ("scfreq_1", 4_000.0), ("scslope_1", 5.0)];
    let mut playing = Playing::new(&[&HARD[..], &cut, &[(id::AUTO_THRESHOLD, 1.0)]].concat());
    let reader = playing.controller.reader();
    let _primed = reader.read();
    playing.tone(120, 1_000.0, [0.5; 2]);
    let seen = reader.read();
    let peak = |db: &[f32]| db.iter().copied().fold(f32::MIN, f32::max);
    let at = |db: &[f32]| (0..db.len()).max_by(|a, b| db[*a].total_cmp(&db[*b])).unwrap() as f32;
    let hz = |db: &[f32]| 20.0 * 1000_f32.powf(at(db) / (crate::SPECTRUM_BINS - 1) as f32);
    assert!((hz(&seen.input) / 1_000.0 - 1.0).abs() < 0.06, "{}", hz(&seen.input));
    assert!(peak(&seen.key) < peak(&seen.input) - 60.0, "behind its cut");
    assert!(peak(&seen.key) > -119.0, "but heard");
    // Half scale on both sides: -9 dB mean each, so -6 LUFS and a little.
    near(seen.input_loudness, -6.0, 0.5);
    near(*seen.input_mean.last().unwrap(), -9.03, 0.2);
    assert_eq!(seen.input_mean[0], -96.0, "before anybody looked");
    assert_eq!(seen.band_reduction, [0.0; 6]);
    assert!(seen.threshold < -30.0, "a key this quiet pulls it down: {}", seen.threshold);
    let feeds = seen.feeds();
    assert_eq!(feeds.len(), 20);

    // Unread for longer than a look lasts it stops. A panel opened again isn't told what
    // was so the last time: nothing, then what plays now.
    let meters = playing.controller.meters();
    playing.tone(PAST_A_LOOK, 1_000.0, [0.5; 2]);
    playing.tone(100, 1_000.0, [0.05; 2]);
    near(meters.readings().input_peak_db[0], -26.0, 0.1);
    for _ in 0..2 {
        let again = reader.read();
        assert_eq!((again.input_loudness, again.key_peak), (-120.0, -120.0));
        assert!(
            [&again.input, &again.output, &again.key]
                .iter()
                .all(|db| db.iter().all(|x| *x == -120.0))
        );
        assert!(again.input_mean.iter().all(|x| *x == -96.0));
        assert_eq!(again.threshold, -30.0, "as set");
        assert_eq!(again.feeds().len(), 20);
    }
    playing.tone(8, 1_000.0, [0.05; 2]);
    let soon = reader.read();
    assert!(
        peak(&soon.input) < -25.0 && soon.input_loudness < -26.0,
        "none of the loud part: {}",
        soon.input_loudness
    );
    playing.tone(120, 1_000.0, [0.05; 2]);
    near(reader.read().input_loudness, -26.0, 0.5);

    let mut banded = Playing::new(&[("bands", 2.0), ("mb_threshold_2", -40.0), ("mb_ratio_2", 8.0)]);
    let reader = banded.controller.reader();
    let _primed = reader.read();
    banded.tone(100, 300.0, [0.5; 2]);
    let seen = reader.read();
    assert_eq!(peak(&seen.key), -120.0, "each band has its own key");
    assert_eq!(seen.threshold, comp::parameters()[0].default as f32, "as set");
    assert!(seen.band_reduction[1] > 10.0, "{:?}", seen.band_reduction);
    assert_eq!(seen.band_reduction[3..], [0.0; 3], "unused");
    assert_eq!(banded.comp.latency(), 0);
}

/// How far it turns down now is among what it shows, for whoever reads that
/// alone: a window or a page whose song plays on another computer.
#[test]
fn how_far_it_turns_down_is_among_its_feeds() {
    let mut playing = Playing::new(&HARD);
    let reader = playing.controller.reader();
    let now = || {
        let feeds = reader.read().feeds();
        feeds.into_iter().find(|(name, _)| name == "gain_reduction").expect("how far").1
    };
    assert_eq!(now(), [0.0], "nothing played yet");
    playing.tone(120, 1_000.0, [0.5; 2]);
    let turned_down = now();
    assert!(turned_down[0] < -3.0, "{turned_down:?}");
    assert_eq!(turned_down, [-f64::from(playing.controller.meters().readings().gr_db)]);
}

/// One sample that is no number, or endless, is gone from the loudness
/// a second later.
#[test]
fn the_loudness_survives_a_broken_sample() {
    for broken in [f32::NAN, f32::INFINITY, f32::MAX] {
        let mut playing = Playing::new(&OPEN);
        let reader = playing.controller.reader();
        let _primed = reader.read();
        playing.tone(100, 1_000.0, [0.5; 2]);
        playing.tone(1, 1_000.0, [broken, 0.5]);
        let feeds = reader.read().feeds();
        assert!(feeds.iter().all(|(_, values)| values.iter().all(|x| x.is_finite())), "{broken}");
        playing.tone(100, 1_000.0, [0.5; 2]);
        let _still_looking = reader.read();
        playing.tone(120, 1_000.0, [0.5; 2]);
        let seen = reader.read();
        near(seen.input_loudness, -6.0, 0.5);
        assert!(seen.output_loudness > -30.0, "{broken}: {}", seen.output_loudness);
    }
}

/// Bands switched on tell no reduction until they play: here the host has
/// yet to give them the delay of the linear phase.
#[test]
fn bands_yet_to_play_tell_no_reduction() {
    let mut playing = Playing::new(&[("bands", 2.0), ("phase", 2.0), ("mb_threshold_2", -40.0), ("mb_ratio_2", 8.0)]);
    let banded = playing.controller.values();
    let mut without = banded;
    without.0[comp::WIDEBAND] = 0.0;
    playing.comp.compensate(playing.controller.latency());
    let reader = playing.controller.reader();
    let _primed = reader.read();
    playing.tone(100, 300.0, [0.5; 2]);
    assert!(reader.read().band_reduction[1] > 10.0);

    playing.controller.set_values(without);
    playing.comp.compensate(0);
    playing.tone(20, 300.0, [0.5; 2]);
    assert_eq!(reader.read().band_reduction, [0.0; 6]);
    playing.controller.set_values(banded);
    assert_eq!(reader.read().band_reduction, [0.0; 6], "set, but no block played");
    playing.tone(20, 300.0, [0.001; 2]);
    assert_eq!(reader.read().band_reduction, [0.0; 6], "played, but still waiting");
    playing.comp.compensate(comp_latency(&banded));
    playing.tone(60, 300.0, [0.5; 2]);
    assert!(reader.read().band_reduction[1] > 10.0);
}

fn comp_latency(values: &Values) -> u32 {
    Comp::with_values(*values, RATE, FRAMES).0.latency()
}

#[test]
fn panel_peaks_and_reduction_follow_the_samples() {
    // 1 kHz at 48 kHz reaches both peaks exactly. Settle the detector
    // before comparing the meter with the audio it actually passed.
    let mut playing = Playing::new(&[
        (id::THRESHOLD, -20.),
        (id::RATIO, 2.),
        (id::KNEE, 0.),
        (id::RELEASE, 300.),
        (id::MAKEUP, 0.),
        (id::AUTO_MAKEUP, 0.),
    ]);
    let meters = playing.controller.meters();
    let out = playing.tone(400, 1000., [0.25, 0.125]);
    let seen = meters.readings();
    for (i, amp) in [0.25_f32, 0.125].into_iter().enumerate() {
        near(seen.input_peak_db[i], 20. * amp.log10(), 0.1);
        near(seen.output_peak_db[i], out[i], 0.1);
    }
    near(seen.gr_db, seen.input_peak_db[0] - out[0], 0.15);
    assert!(seen.gr_db > 1.);
}
