//! What was saved with the engine before `eq.fts@2`: `eq.canonical@1`,
//! whose table was its own (per band `band.<n>.used`, `.on`, `.shape`,
//! `.freq`, `.gain`, `.q`, `.slope`, then `gain_scale` and `output`) in
//! units of its own. Kept only to read old data: an `eq` block keyed by
//! these ids, an algorithm file written against them (`engine
//! "eq.canonical@1"`), a macro or an address naming one.
//!
//! Every old id has one contract id ([`contract_id`]), and an old engine's
//! whole state one set of contract values ([`contract_values`]) that plays
//! the same bits through `eq_dsp::stage::sync`:
//!
//! | old | contract | value |
//! |---|---|---|
//! | `band.<n>.used`, `band.<n>.on` | `on_<n>` | on when both were (the old engine sounded a band only then) |
//! | `band.<n>.shape` | `type_<n>` | the same index (both are the canonical order) |
//! | `band.<n>.freq`, `.gain`, `.slope` | `freq_<n>`, `gain_<n>`, `slope_<n>` | the same |
//! | `band.<n>.q` | `q_<n>` | the engine's Q × √2 (the contract's Q 1 is Butterworth), [`q`] |
//! | `gain_scale` | `gain_scale` | × 100 (a percentage), [`gain_scale`] |
//! | `output` | `output_gain` | the same dB, [`output`] |
//!
//! A converted value is the `f64` the contract's mapping turns back into
//! exactly what the old engine was given ([`q`], [`gain_scale`],
//! [`output`]), found from the plain conversion by stepping a few ulps; so
//! it plays bit for bit when it reaches the engine as `f64`
//! (`BlockProcessor::set_param_exact`). Narrowed to a block's `f32`, it is
//! one `f32` step from it.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::{ParamSpec, Unit};

/// The old engine's id: an algorithm file naming it is read through here.
pub const ENGINE: &str = "eq.canonical@1";

/// Bands the old engine had (the contract's count).
pub const BANDS: usize = ::eq::BANDS;

/// Old targets per band, in order: used, on, shape, freq, gain, q, slope.
pub const FIELDS: usize = 7;

/// How many old targets there were: the bands', then the gain scale and
/// the output.
pub const TARGETS: usize = BANDS * FIELDS + 2;

/// The contract values an old state gives ([`contract_values`]): per band
/// its on, shape, freq, gain, Q and slope, then the gain scale and the
/// output.
pub const COUNT: usize = BANDS * 6 + 2;

/// The old engine's table, as it was (its ids, ranges and defaults): what
/// an old value is clamped to, and what an old state starts at.
#[must_use]
pub fn targets() -> &'static [ParamSpec] {
    // layout:allow(static) the old engine's parameter table, built once and never changed
    static TABLE: std::sync::OnceLock<&'static [ParamSpec]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
        let mut t: Vec<ParamSpec> = Vec::with_capacity(TARGETS);
        for b in 1..=BANDS {
            // Default frequencies spread log-evenly, 30 Hz – 16 kHz.
            let pos = crate::util_f32(b - 1) / crate::util_f32(BANDS - 1);
            let freq = 30.0 * libm::powf(16_000.0 / 30.0, pos);
            t.push(ParamSpec::new(
                leak(format!("band.{b}.used")),
                leak(format!("Band {b} Used")),
                Unit::Toggle,
                0.0,
                1.0,
                0.0,
            ));
            t.push(ParamSpec::new(
                leak(format!("band.{b}.on")),
                leak(format!("Band {b} On")),
                Unit::Toggle,
                0.0,
                1.0,
                1.0,
            ));
            t.push(ParamSpec::choice(
                leak(format!("band.{b}.shape")),
                leak(format!("Band {b} Shape")),
                super::SHAPES,
            ));
            t.push(
                ParamSpec::new(
                    leak(format!("band.{b}.freq")),
                    leak(format!("Band {b} Freq")),
                    Unit::Hz,
                    10.0,
                    30_000.0,
                    freq,
                )
                .skewed(0.25),
            );
            t.push(ParamSpec::new(
                leak(format!("band.{b}.gain")),
                leak(format!("Band {b} Gain")),
                Unit::Db,
                -30.0,
                30.0,
                0.0,
            ));
            t.push(
                ParamSpec::new(
                    leak(format!("band.{b}.q")),
                    leak(format!("Band {b} Q")),
                    Unit::Plain(2),
                    0.025,
                    40.0,
                    0.707,
                )
                .skewed(0.35),
            );
            t.push(ParamSpec::new(
                leak(format!("band.{b}.slope")),
                leak(format!("Band {b} Slope")),
                Unit::Plain(2),
                0.5,
                16.0,
                2.0,
            ));
        }
        t.push(ParamSpec::new("gain_scale", "Gain Scale", Unit::Percent, 0.0, 2.0, 1.0));
        t.push(ParamSpec::new("output", "Output", Unit::Db, -24.0, 24.0, 0.0));
        Box::leak(t.into_boxed_slice())
    })
}

/// Old band field → its contract band id (`eq::BAND_IDS`).
fn band_field(field: &str) -> Option<&'static str> {
    Some(match field {
        "used" | "on" => ::eq::id::BAND_ON,
        "shape" => ::eq::id::BAND_SHAPE,
        "freq" => ::eq::id::BAND_FREQ,
        "gain" => ::eq::id::BAND_GAIN,
        "q" => ::eq::id::BAND_Q,
        "slope" => ::eq::id::BAND_SLOPE,
        _ => return None,
    })
}

/// Old id `old`'s contract id: `band.7.freq` is `freq_7`, both
/// `band.7.used` and `band.7.on` are `on_7`, `output` is `output_gain`.
/// `None` for an id the old engine didn't have.
#[must_use]
pub fn contract_id(old: &str) -> Option<String> {
    match old {
        "gain_scale" => return Some(::eq::id::GAIN_SCALE.into()),
        "output" => return Some(::eq::id::OUTPUT.into()),
        _ => {}
    }
    let (band, field) = old.strip_prefix("band.")?.split_once('.')?;
    let band: usize = band.parse().ok()?;
    (1..=BANDS).contains(&band).then_some(())?;
    Some(::eq::band_id(band_field(field)?, band - 1))
}

/// Whether `id` is one of the old engine's.
#[must_use]
pub fn is_old(id: &str) -> bool {
    contract_id(id).is_some()
}

/// Whether `id` says what holds it was saved with the old engine: an old
/// id the contract doesn't also have. `gain_scale` is both (a factor there,
/// a percentage here), so it is read as old only beside another old id.
#[must_use]
pub fn only_old(id: &str) -> bool {
    is_old(id) && id != ::eq::id::GAIN_SCALE
}

/// The `f64` nearest `guess` that `forward` maps onto `target` exactly, a
/// few dozen ulps either side; when none does, the one it maps nearest.
fn inverse(target: f64, guess: f64, forward: impl Fn(f64) -> f64) -> f64 {
    let miss = |x: f64| (forward(x) - target).abs();
    let (mut best, mut best_miss) = (guess, miss(guess));
    let (mut up, mut down) = (guess, guess);
    for _ in 0..32 {
        if best_miss == 0.0 {
            break;
        }
        up = up.next_up();
        down = down.next_down();
        for x in [up, down] {
            let m = miss(x);
            if m < best_miss {
                (best, best_miss) = (x, m);
            }
        }
    }
    best
}

/// The contract's Q for the old engine's `q`: the value whose engine Q
/// (`eq_dsp::stage::band_q`) is the old one.
#[must_use]
pub fn q(old: f32) -> f64 {
    let old = f64::from(old);
    inverse(old, old * core::f64::consts::SQRT_2, eq_dsp::stage::band_q)
}

/// The contract's Scale (a percentage) for the old gain scale (a factor).
#[must_use]
pub fn gain_scale(old: f32) -> f64 {
    let old = f64::from(old);
    inverse(old, old * 100.0, eq_dsp::stage::gain_scale)
}

/// The contract's Output (dB) for the old output (dB): the value whose
/// gain (`eq_dsp::stage::output_gain`, in `f64`) is the old engine's (its
/// `f32` power of ten).
#[must_use]
pub fn output(old: f32) -> f64 {
    let gain = f64::from(crate::db_to_gain(old));
    if gain <= 0.0 {
        return f64::from(old);
    }
    inverse(gain, 20.0 * libm::log10(gain), eq_dsp::stage::output_gain)
}

/// Where band `band` (0 is the first) field `field` (`eq::BAND_IDS`' order)
/// is in the contract's list.
const fn band_position(band: usize, field: usize) -> usize {
    ::eq::STAGE_PARAMETERS + band * ::eq::BAND_PARAMETERS + field
}

/// The contract's Scale's and Output's places (`eq::position`, which a
/// test holds these to).
pub const GAIN_SCALE_POSITION: usize = 4;
pub const OUTPUT_POSITION: usize = 1;

/// The contract's values, by position, for an old engine given `old` (its
/// targets' values by index, as it was given them: clamped to [`targets`]).
/// Every band's on, shape, freq, gain, Q and slope, then the Scale and the
/// Output. Allocation-free.
///
/// # Panics
///
/// When `old` isn't [`TARGETS`] long: a caller's bug.
#[must_use]
pub fn contract_values(old: &[f32]) -> [(usize, f64); COUNT] {
    assert_eq!(old.len(), TARGETS, "an old engine's every target");
    let mut out = [(0, 0.0); COUNT];
    for band in 0..BANDS {
        let at = |field: usize| old[band * FIELDS + field];
        let on = at(0) >= 0.5 && at(1) >= 0.5;
        let fields = [
            if on { 1.0 } else { 0.0 },
            dsp_core::num::count_to_f64(dsp_core::num::f32_to_index(at(2))),
            f64::from(at(3)),
            f64::from(at(4)),
            q(at(5)),
            f64::from(at(6)),
        ];
        for (field, value) in fields.into_iter().enumerate() {
            out[band * 6 + field] = (band_position(band, field), value);
        }
    }
    out[COUNT - 2] = (GAIN_SCALE_POSITION, gain_scale(old[TARGETS - 2]));
    out[COUNT - 1] = (OUTPUT_POSITION, output(old[TARGETS - 1]));
    out
}

/// An old state's values: every target at its default.
#[must_use]
pub fn defaults() -> Vec<f32> {
    targets().iter().map(|t| t.default).collect()
}

#[cfg(test)]
mod old_engine;
#[cfg(test)]
mod tests;
