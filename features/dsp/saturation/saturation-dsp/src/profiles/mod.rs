//! How a saturation profile's knobs reach the DSP.
//!
//! The profiles themselves — the five circuits, their [`Voicing`]s, the
//! rail — are the `saturation` contract's (`saturation::profiles`), moved
//! there so a face needs no DSP to list them. What stays here is the one
//! place that knows how a knob reaches the engine: [`apply`] points the
//! class-A preamp and the quantiser at a profile, and [`deluxe_params`] /
//! [`bluebox_params`] map the same knobs onto the measured models. The
//! plugin shell and the editor both go through it, which is why the curve
//! drawn on a panel is the transfer function the audio thread applies
//! rather than a drawing of one.

use saturation::SatFreq;
use saturation::profiles::{Character, Controls, Profile, Voicing};

/// A centred trim: 0.5 is `at_noon`, and the ends reach `lo` and `hi`.
fn trim(knob: f32, at_noon: f32, lo: f32, hi: f32) -> f32 {
    let k = knob.clamp(0.0, 1.0);
    if k >= 0.5 {
        ((hi - at_noon) * (k - 0.5)).mul_add(2.0, at_noon)
    } else {
        ((at_noon - lo) * k).mul_add(2.0, lo)
    }
}

/// A centred trim on a multiplier, so the two halves of the knob feel the
/// same: 0.5 is `at_noon`, the ends are `at_noon` times 2^∓`octaves`.
fn trim_ratio(knob: f32, at_noon: f32, octaves: f32) -> f32 {
    let k = (knob.clamp(0.0, 1.0) - 0.5) * 2.0 * octaves;
    // This runs on the setter path, not per sample, and the crate links std,
    // so the real `exp2` is the honest answer. (It was a hand-rolled cubic
    // with exponent surgery — `as` casts the strict lints rightly refused.)
    at_noon * k.exp2()
}

/// Point the engine at a profile.
///
/// This is the only place that knows how a knob reaches the DSP. The plugin
/// calls it every block; the editor calls it to draw the curve, which is why
/// the picture on the panel is the transfer function the audio thread will
/// actually apply rather than a drawing of one.
pub fn apply(profile: &Profile, controls: &Controls, pre: &mut crate::preamp::ClassAPreamp, digital: &mut crate::digital::DigitalStage) {
    use crate::digital::BITS_OFF;
    use crate::preamp::TILT_MAX_DB;

    let v = profile.voicing;

    pre.positive = v.positive;
    pre.negative = v.negative;
    // The scale multiplies how far the knob *travels*, not the gain itself,
    // so a closed Drive is unity on all nine — no profile is being driven
    // when the control says it is not.
    pre.drive = (controls.drive.clamp(0.0, 1.0) * 15.0).mul_add(v.drive_scale, 1.0);
    pre.q_point = (controls.bias.clamp(0.0, 1.0) - 0.5).mul_add(1.2, v.q_point).clamp(-1.0, 1.0);
    pre.skew = v.skew;
    pre.headroom = v.headroom;
    pre.knee = v.knee;
    pre.crossover = v.crossover;
    pre.mix = 1.0;
    pre.output_gain = 1.0;

    // The quantiser starts transparent and only the profiles that name it
    // move it — a `Bits` knob on a valve would be a knob that does nothing.
    digital.bits = BITS_OFF;
    digital.rate = 1.0;
    digital.dither = 0.0;

    // The sag knob is "Dither" on the digital panel, because a quantiser has
    // no operating point to droop. Same knob, different machine.
    if v.digital {
        digital.dither = controls.sag.clamp(0.0, 1.0);
        pre.sag = 0.0;
    } else {
        pre.sag = trim(controls.sag, v.sag, 0.0, 1.0);
    }
    pre.set_sag_ms(v.sag_ms);
    // The knob trims by half the engine's range, not all of it. The makeup
    // below is measured on the static transfer, which cannot see a filter —
    // so a tilt wide enough to keep the stage linear in one band while
    // saturating it in another is a tilt the level match gets wrong. Half the
    // range is plenty of character and stays inside what the match can track.
    pre.set_tilt_db(
        (controls.tilt.clamp(0.0, 1.0) - 0.5)
            .mul_add(TILT_MAX_DB, v.tilt_db)
            .clamp(-TILT_MAX_DB, TILT_MAX_DB),
    );

    apply_character(v.character_a, controls.character_a, &v, pre, digital);
    apply_character(v.character_b, controls.character_b, &v, pre, digital);

    // Last, because it measures everything above. A clipper gets none: its
    // ceiling is fixed and its drive is genuinely level, so there is nothing
    // to give back. Everything else is level-matched, which is what lets you
    // audition a Fuzz against a Triode and hear the circuit rather than the
    // 25 dB between them.
    // A digital stage has no coupling either: nothing biased it, and a
    // blocker after a clip would lift its peaks past the ceiling.
    pre.dc_block = !v.digital;
    if v.digital {
        pre.makeup = crate::preamp::Makeup::None;
    } else {
        pre.refresh_makeup();
    }
}

fn apply_character(
    role: Character,
    knob: f32,
    v: &Voicing,
    pre: &mut crate::preamp::ClassAPreamp,
    digital: &mut crate::digital::DigitalStage,
) {
    let knob = knob.clamp(0.0, 1.0);
    match role {
        Character::None | Character::ModelA | Character::ModelB => {}
        Character::Skew => pre.skew = trim(knob, v.skew, 0.0, 0.9),
        Character::Headroom => {
            let room = trim_ratio(knob, v.headroom, 1.5);
            // On a clipper the same field is the Ceiling, and a ceiling only
            // comes down. Raising it above full scale would be a control that
            // makes the plugin louder than its input while claiming to be
            // limiting it — and with no makeup to take that back.
            pre.headroom = if v.digital { room.min(v.headroom) } else { room };
        }
        Character::SagTime => pre.set_sag_ms(trim_ratio(knob, v.sag_ms, 2.0)),
        Character::Knee => pre.knee = trim(knob, v.knee, 0.0, 1.0),
        Character::Crossover => pre.crossover = trim(knob, v.crossover, 0.0, 1.0),
        // Word length, cubed. Bits are logarithmic in what they cost you and
        // linear in the number, so a linear knob spends most of its travel in
        // the region where nothing is audible. Cubed, noon lands near five
        // bits — a profile called Bitcrush should arrive crushed — and fully
        // up is genuinely off rather than merely quiet.
        Character::Bits => digital.bits = (knob * knob * knob).mul_add(22.0, 2.0),
        // …and rate the other way round, so both digital knobs read
        // "clockwise is cleaner" like every other control on the panel.
        Character::Rate => {
            let down = 1.0 - knob;
            digital.rate = (down * down).mul_add(31.0, 1.0);
        }
    }
}

/// The panel's knobs as the Deluxe engine's controls.
///
/// Drive → Crush 0..10, Character A → Crunch 0..10, Character B → Darkness
/// (20 kHz fully anticlockwise to 500 Hz, logarithmic), Sag → the Release
/// switch (On above noon). Mix is the engine's own equal-power law, so the
/// plugin hands it over rather than crossfading itself; Output stays the
/// plugin's.
#[must_use]
pub fn deluxe_params(c: &Controls) -> crate::deluxe::DeluxeParams {
    let unit = |v: f32| f64::from(v.clamp(0.0, 1.0));
    crate::deluxe::DeluxeParams {
        crush: unit(c.drive) * 10.0,
        crunch: unit(c.character_a) * 10.0,
        darkness_hz: 20_000.0 * (500.0_f64 / 20_000.0).powf(unit(c.character_b)),
        mix: unit(c.mix) * 100.0,
        release_on: c.sag > 0.5,
    }
}

/// The panel's knobs as the Bluebox engine's controls.
///
/// Drive → Pentode (`100·√drive`, so the default quarter-turn is the
/// reference's 50), Character A → Triode 0..100, Character B → Saturation
/// (In above zero, amount 0..100), Bias → Density
/// −100..+100 (noon is 0), Tilt → Air (In past noon, amount from there),
/// Sag → Cal (Dark / Norm / Bright in thirds). Sat Freq and Alt Tube come
/// from the profile (the rail's variants). Mix is the engine's (linear);
/// Output stays the plugin's.
#[must_use]
pub fn bluebox_params(c: &Controls, sat_freq: SatFreq, alt_tube: bool) -> crate::bluebox::BlueboxParams {
    use crate::bluebox::{BlueboxParams, Cal};
    let unit = |v: f32| f64::from(v.clamp(0.0, 1.0));
    BlueboxParams {
        pentode: 100.0 * unit(c.drive).sqrt(),
        triode: unit(c.character_a) * 100.0,
        saturation_in: c.character_b > 0.01,
        saturation: unit(c.character_b) * 100.0,
        saturation_freq: sat_freq,
        alt_tube,
        air_in: c.tilt > 0.5,
        air: ((unit(c.tilt) - 0.5) * 200.0).max(0.0),
        cal: if c.sag < 1.0 / 3.0 {
            Cal::Dark
        } else if c.sag > 2.0 / 3.0 {
            Cal::Bright
        } else {
            Cal::Norm
        },
        density: (unit(c.bias) - 0.5) * 200.0,
        input_db: 0.0,
        output: 50.0,
        mix: unit(c.mix) * 100.0,
    }
}

#[cfg(test)]
mod tests {
    use saturation::profiles::{PROFILES, profile_by_id};

    use super::*;

    /// Every voicing must be inside the ranges the engine clamps to. A
    /// setting the DSP silently corrects is a mapping nobody can read.
    #[test]
    fn every_voicing_is_in_range() {
        for profile in PROFILES {
            let v = profile.voicing;
            assert!((-1.0..=1.0).contains(&v.q_point), "{} q_point", profile.id);
            assert!((0.0..=1.0).contains(&v.sag), "{} sag", profile.id);
            assert!((1.0..=500.0).contains(&v.sag_ms), "{} sag_ms", profile.id);
            assert!((-1.0..=1.0).contains(&v.skew), "{} skew", profile.id);
            assert!((0.05..=16.0).contains(&v.headroom), "{} headroom", profile.id);
            assert!((0.0..=1.0).contains(&v.knee), "{} knee", profile.id);
            assert!((0.0..=1.0).contains(&v.crossover), "{} crossover", profile.id);
            assert!(v.drive_scale > 0.0, "{} drive_scale", profile.id);
            assert!(v.tilt_db.abs() <= crate::preamp::TILT_MAX_DB, "{} tilt_db", profile.id,);
        }
    }

    // ── The mapping ──────────────────────────────────────────────────────

    use crate::digital::{BITS_OFF, DigitalStage};
    use crate::preamp::ClassAPreamp;

    fn engine(id: &str, controls: Controls) -> (ClassAPreamp, DigitalStage) {
        let mut pre = ClassAPreamp::new(48_000.0);
        let mut digital = DigitalStage::new();
        apply(profile_by_id(id).unwrap(), &controls, &mut pre, &mut digital);
        (pre, digital)
    }

    fn db(x: f32) -> f32 {
        20.0 * x.max(1.0e-9).log10()
    }

    /// Noon is the circuit as designed. This is the contract the whole panel
    /// rests on: if a centred knob moved the voicing, nobody could reason
    /// about what a profile is.
    #[test]
    fn every_knob_at_noon_is_the_voicing_and_nothing_else() {
        for profile in PROFILES {
            let (pre, digital) = engine(profile.id, Controls::default());
            let v = profile.voicing;
            assert_eq!(pre.positive, v.positive, "{}", profile.id);
            assert_eq!(pre.negative, v.negative, "{}", profile.id);
            assert!((pre.q_point - v.q_point).abs() < 1.0e-5, "{}", profile.id);
            assert!((pre.skew - v.skew).abs() < 1.0e-5, "{}", profile.id);
            assert!((pre.headroom - v.headroom).abs() < 1.0e-3, "{}", profile.id);
            assert!((pre.knee - v.knee).abs() < 1.0e-5, "{}", profile.id);
            assert!((pre.crossover - v.crossover).abs() < 1.0e-5, "{}", profile.id);
            assert!((pre.tilt_db() - v.tilt_db).abs() < 1.0e-4, "{}", profile.id);
            if !v.digital {
                assert!((pre.sag - v.sag).abs() < 1.0e-5, "{}", profile.id);
                assert!((pre.sag_ms() - v.sag_ms).abs() < 1.0e-2, "{}", profile.id);
                assert!(digital.is_transparent(), "{} crushes", profile.id);
            }
        }
    }

    /// An analogue profile must never touch the quantiser, at any knob
    /// position. Its two circuit knobs are wired elsewhere, and a stray
    /// bit-depth would be a sound nobody asked for.
    #[test]
    fn no_analogue_profile_can_reach_the_quantiser() {
        for profile in PROFILES.iter().filter(|p| !p.voicing.digital) {
            for k in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let controls = Controls {
                    drive: k,
                    bias: k,
                    sag: k,
                    tilt: k,
                    character_a: k,
                    character_b: k,
                    mix: k,
                };
                let (_, digital) = engine(profile.id, controls);
                assert!(digital.is_transparent(), "{} quantises at {k}", profile.id,);
            }
        }
    }

    /// …and the digital ones must be able to. Fully clockwise is clean,
    /// fully anticlockwise is destroyed — the direction every other knob on
    /// the panel reads in.
    #[test]
    fn the_crusher_runs_clean_clockwise_and_coarse_anticlockwise() {
        let clean = Controls {
            character_a: 1.0,
            character_b: 1.0,
            ..Default::default()
        };
        let (_, digital) = engine("crush", clean);
        assert!(digital.is_transparent(), "fully up must be off");

        let coarse = Controls {
            character_a: 0.0,
            character_b: 0.0,
            ..Default::default()
        };
        let (_, digital) = engine("crush", coarse);
        assert!(digital.bits <= 3.0, "bits: {}", digital.bits);
        assert!(digital.rate >= 16.0, "rate: {}", digital.rate);
        assert!(digital.bits < BITS_OFF);
    }

    /// The claim the tube family is sold on, measured rather than asserted:
    /// at the settings it ships with, a Triode makes more 2nd than 3rd and a
    /// Transistor does the reverse. If a refactor ever swaps the shapers
    /// around — or quietly drives the valve past its knee, where every
    /// circuit squares up and sounds the same — this is what notices.
    #[test]
    fn a_triode_is_even_and_a_transistor_is_odd() {
        let spectrum = |id: &str| {
            let (pre, _) = engine(id, Controls::default());
            let mut h = [0.0f32; 6];
            crate::preamp::analysis::harmonic_spectrum(&pre, &mut h);
            h
        };
        let tube = spectrum("triode");
        assert!(
            db(tube[1]) > db(tube[2]),
            "a triode leads with its 2nd: H2={} H3={}",
            db(tube[1]),
            db(tube[2]),
        );
        let ss = spectrum("transistor");
        assert!(
            db(ss[2]) > db(ss[1]) + 20.0,
            "a matched pair makes odd harmonics: H2={} H3={}",
            db(ss[1]),
            db(ss[2]),
        );
    }

    /// Heat is the even-harmonic knob, and it has to actually be one.
    #[test]
    fn heat_rides_the_even_harmonics() {
        let h2 = |knob: f32| {
            let (pre, _) = engine(
                "triode",
                Controls {
                    character_a: knob,
                    ..Default::default()
                },
            );
            let mut h = [0.0f32; 4];
            crate::preamp::analysis::harmonic_spectrum(&pre, &mut h);
            db(h[1])
        };
        assert!(h2(1.0) > h2(0.0) + 6.0, "Heat must move H2: {} → {} dB", h2(0.0), h2(1.0),);
    }

    /// Switching circuits must be a change of character, not of volume.
    ///
    /// This is the one that caught the real bug: dividing by the drive is
    /// only unity for small signals, so a Fuzz at twelve times drive — where
    /// the output is bounded by the headroom, not by the slope — came out
    /// 25 dB below everything else. Nobody would have called that a DSP
    /// error; they would have called the Fuzz useless.
    #[test]
    fn no_profile_is_a_volume_change_when_you_switch_to_it() {
        let mut levels = Vec::new();
        for profile in PROFILES.iter().filter(|p| !p.voicing.digital) {
            let (mut pre, _) = engine(profile.id, Controls::default());
            let mut peak = 0.0f32;
            for i in 0..9_600 {
                // −6 dBFS, the level the makeup is matched at.
                let x = (std::f32::consts::TAU * 220.0 * i as f32 / 48_000.0).sin() * 0.5;
                let y = pre.process(0, x);
                if i > 4_800 {
                    peak = peak.max(y.abs());
                }
            }
            levels.push((profile.id, db(peak)));
        }
        let loudest = levels.iter().map(|(_, l)| *l).fold(f32::MIN, f32::max);
        let quietest = levels.iter().map(|(_, l)| *l).fold(f32::MAX, f32::min);
        assert!(loudest - quietest < 9.0, "the rail spans {:.1} dB: {levels:?}", loudest - quietest,);
    }

    /// Whatever the knobs are doing, no profile may run away. A saturator
    /// that can be driven past its own ceiling is a speaker repair.
    #[test]
    fn nothing_explodes_at_any_setting() {
        for profile in PROFILES {
            for k in [0.0, 0.5, 1.0] {
                let controls = Controls {
                    drive: 1.0,
                    bias: k,
                    sag: k,
                    tilt: k,
                    character_a: k,
                    character_b: k,
                    mix: 1.0,
                };
                let (mut pre, mut digital) = engine(profile.id, controls);
                let mut worst = 0.0f32;
                for i in 0..4_800 {
                    let x = (std::f32::consts::TAU * 220.0 * i as f32 / 48_000.0).sin();
                    let mut y = pre.process(0, x);
                    if profile.voicing.digital {
                        y = digital.process(0, y);
                    }
                    assert!(y.is_finite(), "{} went non-finite at {k}", profile.id);
                    worst = worst.max(y.abs());
                }
                assert!(worst < 4.0, "{} reached {worst} at {k}", profile.id);
            }
        }
    }

    /// The clipper squares a low tone off at its ceiling and lets one under
    /// it through as it came: no coupling after the clip tilts the flat top
    /// past the ceiling, and no blocker takes the lows down (KClip3's
    /// stand-in: a 60 Hz tone clipped at −16.4 dB came out at −14.5).
    #[test]
    fn the_clipper_holds_a_low_tone_at_its_ceiling_and_passes_one_under_it() {
        let tone = |level: f32, i: usize| level * (std::f32::consts::TAU * 60.0 * i as f32 / 48_000.0).sin();
        let (mut pre, mut digital) = engine(
            "clip",
            Controls {
                drive: 0.0,
                ..Controls::default()
            },
        );
        let mut over = 0.0f32;
        for i in 0..48_000 {
            let y = digital.process(0, pre.process(0, tone(4.0, i)));
            if i > 4_800 {
                over = over.max(y.abs());
            }
        }
        let ceiling = profile_by_id("clip").unwrap().voicing.headroom;
        assert!(
            (over - ceiling).abs() < 1.0e-3,
            "a tone 12 dB over peaks at {over}, the ceiling is {ceiling}"
        );
        let (mut pre, mut digital) = engine(
            "clip",
            Controls {
                drive: 0.0,
                ..Controls::default()
            },
        );
        let mut worst = 0.0f32;
        for i in 0..48_000 {
            let x = tone(0.25, i);
            let y = digital.process(0, pre.process(0, x));
            if i > 4_800 {
                worst = worst.max((y - x).abs());
            }
        }
        assert!(worst < 1.0e-4, "a tone 12 dB under is changed by {worst}");
    }
}
