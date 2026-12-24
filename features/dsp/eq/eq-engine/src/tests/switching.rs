//! Switching a band while it sounds never clicks: by its `on` and its
//! bypass, in every phase mode, a spectral band's latency coming and going
//! with it included.

use crate::{Eq, EqController, Values};
use audio::Audio;
use eq::id;
use processor::{Format, Processor as _, Rig};
use time::{Block, SampleRate};

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 64;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};
const BAND: usize = 2;

/// Frame `at` of 100 Hz at 0.2: 0.0026 from one sample to the next at most.
fn tone(at: u64) -> f32 {
    0.2 * (std::f32::consts::TAU * (at % 480) as f32 / 480.0).sin()
}

fn at(field: &str) -> usize {
    eq::position(&eq::band_id(field, BAND))
        .or_else(|| eq::position(field))
        .expect("an EQ parameter")
}

fn values(set: &[(&str, f64)]) -> Values {
    let mut values = Values::default();
    for (field, value) in [(id::BAND_ON, 1.0), (id::BAND_FREQ, 100.0)].iter().chain(set) {
        values.0[at(field)] = *value;
    }
    values
}

fn set(controller: &EqController, field: &str, value: f64) {
    let index = at(field);
    controller
        .set_index(index as u32, eq::parameters()[index].normalize(value))
        .expect("an EQ parameter");
}

/// The largest step between two samples of `heard`.
fn jump(heard: &[f32]) -> f32 {
    heard.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0, f32::max)
}

/// What `eq` makes of the tone's block from frame `start`, allocating nothing.
fn play_block(eq: &mut crate::EqProcessor, rig: &mut Rig, start: u64) -> Vec<f32> {
    rig.clear_inputs(FRAMES);
    let sound = rig.input::<Audio>(0).expect("a sound in");
    for channel in 0..2 {
        for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
            *sample = tone(start + k as u64);
        }
    }
    architect::rt::assert_no_alloc(|| rig.run(eq, &Block::new(start, FRAMES, RATE)));
    rig.output::<Audio>(0).expect("a sound out").channel(0).to_vec()
}

/// A second of the tone, `field` going to `there` at its middle blocks and
/// back 15 blocks on: the largest step before, and from the switch on.
fn switched(mut eq: crate::EqProcessor, controller: &EqController, field: &str, there: f64, back: f64) -> (f32, f32) {
    let mut rig = Rig::new(&eq, &FORMAT);
    let mut heard = Vec::new();
    // Off a crest of the tone, where a cut shows most.
    let (first, second) = (400, 415);
    for n in 0..800_u64 {
        match n {
            _ if n == first => set(controller, field, there),
            _ if n == second => set(controller, field, back),
            _ => {}
        }
        heard.extend(play_block(&mut eq, &mut rig, n * u64::from(FRAMES)));
    }
    let switch = first as usize * FRAMES as usize;
    (jump(&heard[switch - 2_000..switch]), jump(&heard[switch - 1..]))
}

#[test]
fn a_dynamic_band_switched_mid_tone_never_clicks_or_allocates() {
    let mut clicks = Vec::new();
    for (mode, phase) in eq::PHASE_MODES.iter().enumerate() {
        // 12 and 24 dB/oct: its own filter, and the static cascade it rides.
        for slope in [2.0, 4.0] {
            for (field, off, on) in [(id::BAND_BYPASS, 1.0, 0.0), (id::BAND_ON, 0.0, 1.0)] {
                let band = [
                    (id::PHASE_MODE, mode as f64),
                    (id::LINEAR_PHASE_RES, 0.0),
                    (id::BAND_GAIN, 12.0),
                    (id::BAND_SLOPE, slope),
                    (id::BAND_DYN_RANGE, 3.0),
                ];
                let (controller, eq) = Eq::with_values(values(&band), RATE, FRAMES);
                let (steady, switching) = switched(eq, &controller, field, off, on);
                // The fade's own slope on top of the band's: half as much again.
                if !(steady > 0.008 && switching < 1.5 * steady) {
                    clicks.push(format!("{phase}, slope {slope}, {field}: {switching:.4}, was {steady:.4}"));
                }
            }
        }
    }
    assert!(clicks.is_empty(), "{clicks:#?}");
}

/// Another spectral band bypassed: the ones after it keep their own
/// reduction, so what they do doesn't move.
#[test]
fn bypassing_a_spectral_band_leaves_the_others_their_own_reduction() {
    let values = values(&[
        (id::BAND_DYN_RANGE, -12.0),
        (id::BAND_SPECTRAL, 1.0),
        (id::BAND_DYN_AUTO, 0.0),
        (id::BAND_DYN_THRESHOLD, -60.0),
    ]);
    let mut both = values;
    // The band after it, at the same place, never reaches its threshold.
    for (field, value) in [
        (id::BAND_ON, 1.0),
        (id::BAND_FREQ, 100.0),
        (id::BAND_DYN_RANGE, -12.0),
        (id::BAND_SPECTRAL, 1.0),
        (id::BAND_DYN_AUTO, 0.0),
        (id::BAND_DYN_THRESHOLD, 0.0),
    ] {
        both.0[eq::position(&eq::band_id(field, BAND + 1)).expect("an EQ parameter")] = value;
    }
    let mut stage = crate::stage(&both, RATE, FRAMES);
    let mut start = 0;
    let mut play = |stage: &mut crate::Stage, blocks: u64| {
        for _ in 0..blocks {
            let mut left: Vec<f64> = (0..u64::from(FRAMES)).map(|k| f64::from(tone(start + k))).collect();
            let mut right = left.clone();
            stage.process(&mut left, &mut right);
            start += u64::from(FRAMES);
        }
    };
    play(&mut stage, 1_000);
    let moved = |stage: &crate::Stage, band: usize| stage.parametric.live_dyn_gain_db(band).expect("a spectral band").abs();
    assert!(moved(&stage, BAND) > 3.0 && moved(&stage, BAND + 1) < 0.01);
    both.0[eq::bypass_position(BAND)] = 1.0;
    crate::sync(&mut stage, &both);
    // The next analysis, and no further: what it held is still there to see.
    for _ in 0..20 {
        play(&mut stage, 1);
        assert!(
            moved(&stage, BAND + 1) < 0.01,
            "it took the bypassed band's: {} dB",
            moved(&stage, BAND + 1)
        );
    }
}

/// The only spectral band bypassed and brought back: its latency goes and
/// comes with it, on the block a graph compensates it from, without a click.
#[test]
fn a_spectral_bands_latency_comes_and_goes_without_a_click() {
    let band = [(id::BAND_DYN_RANGE, -6.0), (id::BAND_SPECTRAL, 1.0)];
    let (controller, mut eq) = Eq::with_values(values(&band), RATE, FRAMES);
    eq.compensate(controller.latency());
    let mut rig = Rig::new(&eq, &FORMAT);
    let mut heard = Vec::new();
    let mut start = 0;
    let mut play = |eq: &mut crate::EqProcessor, blocks: usize| {
        let from = heard.len();
        for _ in 0..blocks {
            heard.extend(play_block(eq, &mut rig, start));
            start += u64::from(FRAMES);
        }
        // From the last sample before, so a jump on the first is seen.
        jump(&heard[from.saturating_sub(1)..])
    };
    play(&mut eq, 400);
    // Back again before it is out, too: 1 block on, its fade is 2.
    for (bypassed, blocks) in [(1.0, 200), (0.0, 200), (1.0, 1), (0.0, 200), (1.0, 200), (0.0, 1), (1.0, 200)] {
        set(&controller, id::BAND_BYPASS, bypassed);
        // The graph hears of the latency some blocks on.
        let waiting = play(&mut eq, 3);
        eq.compensate(controller.latency());
        let worst = waiting.max(play(&mut eq, blocks));
        // 0.4 from crest to trough over the fade's 128 samples, on the tone's own.
        assert!(worst < 0.007, "bypass {bypassed} for {blocks} blocks: {worst:.4}");
    }
    assert_eq!(eq.latency(), 0);
}
