//! Fractional filter slopes — the steepnesses between the integer orders.
//!
//! Pro-Q's slope control is continuous: `raw * 6` dB/oct, so a band can ask
//! for 7.5, 15.25 or 30.26 dB/oct. **137 bands across 61 of the 171 factory
//! presets do**, spread over bells, shelves and cuts alike, so rounding to the
//! nearest integer order is not a rare approximation — it is a visible one.
//!
//! # Why this is not just "a filter with a fractional order"
//!
//! A rational transfer function's asymptotic slope is always a whole number of
//! poles, i.e. a multiple of 6 dB/oct. There is no biquad cascade whose tail
//! falls at 15 dB/oct forever. What *is* achievable — and what anyone means by
//! a 15 dB/oct filter — is that slope **over the band you can hear**, which is
//! the classical fractional-order approximation: interleave poles and zeros on
//! a log-frequency ladder so the magnitude staircases downward at the average
//! rate you asked for.
//!
//! One cell of the ladder is a pole and a zero `f * W` octaves apart inside a
//! window `W` octaves wide. Between them the response moves at the full
//! 6 dB/oct a single pole gives; outside them it is flat. Averaged over the
//! cell that is `6 * f` dB/oct, and repeating the cell down the spectrum
//! extends the rate as far as it is wanted. The ripple is the price, and it
//! shrinks with the cell width.
//!
//! That is what a slope under one pole gets here ([`sections`]). From one pole
//! up the poles themselves can carry the slope across the audible band, with a
//! resonance and a corner 3 dB down: [`cut`].

use crate::inline::{InlineVec, inline_vec};

use crate::design::biquad::Coeffs;

/// Octaves per ladder cell.
///
/// Narrower cells ripple less and cost more sections. At one octave the ripple
/// is under a decibel for any fraction, which is well below the ~1 dB the
/// comparison against Pro-Q resolves.
const CELL_OCTAVES: f64 = 1.0;

/// How many cells to lay down.
///
/// One per octave, and the ladder has to reach the end of the spectrum or the
/// response simply stops falling where it runs out. Four cells did: on "Gentle
/// Stereo Narrowing" a 1.3 dB/oct high cut cornered at 110 Hz went flat above
/// 1.8 kHz, where the plugin kept rolling off — 5 dB adrift by 12.8 kHz.
///
/// Ten covers the whole audio band from any corner. Cells that would land past
/// Nyquist, or below hearing, are dropped as they are laid, so the extra ones
/// cost nothing when the corner does not need them.
const CELLS: usize = 10;

/// The number of biquads [`sections`] returns.
pub const SECTION_COUNT: usize = CELLS / 2;

/// One first-order section `g * (s + wz) / (s + wp)`, bilinear-transformed.
///
/// Returned as `[b0, b1, a1]` — the second-order terms are zero, so a pair of
/// them multiply into one biquad without any coefficients colliding.
///
/// The `g` matters. This section's asymptotes are `g * wz / wp` at DC and `g`
/// up top, so a ladder that leaves `g` at 1 pins the **top** to unity. That is
/// what a low cut wants and the opposite of what a high cut wants: leaving it
/// at 1 for a high cut lifted the passband by the whole ladder ratio instead
/// of lowering the stop band, which measured as a flat +52 dB.
fn first_order(zero_hz: f64, pole_hz: f64, sample_rate: f64, unity_at_dc: bool) -> [f64; 3] {
    let nyquist = sample_rate * 0.5;
    // Pre-warp so the bilinear transform puts the corners where they were
    // asked for rather than where the frequency warping leaves them.
    let warp = |hz: f64| {
        let hz = hz.clamp(1.0, nyquist * 0.999);
        2.0 * sample_rate * (std::f64::consts::PI * hz / sample_rate).tan()
    };
    let wz = warp(zero_hz);
    let wp = warp(pole_hz);
    let g = if unity_at_dc { wp / wz } else { 1.0 };
    let k = 2.0 * sample_rate;
    let den = k + wp;
    [g * (k + wz) / den, g * (wz - k) / den, (wp - k) / den]
}

/// Multiply two first-order sections into one biquad.
fn combine(a: [f64; 3], b: [f64; 3]) -> Coeffs {
    // (b0 + b1 z^-1)(c0 + c1 z^-1) over (1 + a1 z^-1)(1 + d1 z^-1)
    [
        1.0,
        a[2] + b[2],
        a[2] * b[2],
        a[0] * b[0],
        a[0].mul_add(b[1], a[1] * b[0]),
        a[1] * b[1],
    ]
}

/// A single-pole cut — 6 dB/oct, the shallowest slope Pro-Q offers.
///
/// The cascade designs start at second order and returned a pass-through below
/// it, so a 6 dB/oct low or high cut did nothing at all. 28 bands in the Pro-Q
/// factory library ask for one.
#[must_use]
pub fn first_order_cut(freq_hz: f64, sample_rate: f64, high_pass: bool) -> Coeffs {
    let nyquist = sample_rate * 0.5;
    let hz = freq_hz.clamp(1.0, nyquist * 0.999);
    let wp = 2.0 * sample_rate * (std::f64::consts::PI * hz / sample_rate).tan();
    let k = 2.0 * sample_rate;
    let den = k + wp;
    let a1 = (wp - k) / den;
    if high_pass {
        // H(s) = s / (s + wp): a zero at DC.
        let g = k / den;
        [1.0, a1, 0.0, g, -g, 0.0]
    } else {
        // H(s) = wp / (s + wp).
        let g = wp / den;
        [1.0, a1, 0.0, g, g, 0.0]
    }
}

/// A cut whose slope lies between two whole steps.
///
/// `poles` is the slope in poles (6 dB/oct each) and isn't a whole number;
/// from one pole up. Q 1 is the flattest.
///
/// A flat-topped cut of a whole order puts its poles on a circle, each pair
/// at an angle that depends on the order alone. That angle is as good for an
/// order between two whole ones, so the pairs move from the lower step's
/// places to the upper one's as the slope turns, and nothing jumps. What's
/// left is where the response ends up far below the corner: the next whole
/// order would have one more zero at DC than the lower one, and the slope
/// between them has that zero on its way there. It sits where the corner
/// stays 3 dB down, which is what a corner is.
///
/// Q acts on the least damped pair and on nothing else, so a resonance keeps
/// its height across the slope's whole range.
#[must_use]
pub fn cut(freq_hz: f64, q: f64, poles: f64, sample_rate: f64, high_pass: bool) -> InlineVec<Coeffs> {
    use std::f64::consts::{FRAC_PI_2, SQRT_2};
    let poles = poles.max(1.0);
    let q = q.max(1.0e-3);
    let freq_hz = freq_hz.clamp(1.0, sample_rate * 0.4995);
    let order = dsp_core::num::f64_to_index(poles.ceil()).max(2);
    let odd = order % 2 == 1;
    let pairs = order / 2;
    let damping = |pair: usize| 2.0 * (dsp_core::num::count_to_f64(2 * pair + 1) * FRAC_PI_2 / poles).sin();
    // What the cut loses at its corner before the zero gives some back.
    let square: f64 = (0..pairs).map(|pair| damping(pair).powi(2)).product();
    let zero = (if odd { square } else { 0.5 * square } - 1.0).max(0.0).sqrt();
    // Below two poles the one pair is also the one with the zero, and the
    // resonance comes in with the second pole.
    let q = if order == 2 { (poles - 1.0).mul_add(q - 1.0, 1.0) } else { q };
    let zero = if order == 2 { zero / q } else { zero };

    let corner = Corner::new(freq_hz, sample_rate, high_pass);
    let mut sections = InlineVec::new();
    for pair in 0..pairs {
        let damping = if pair == 0 { damping(0) / q } else { damping(pair) };
        let last = pair + 1 == pairs;
        sections.push(if last && !odd {
            corner.pair(damping, Some(zero))
        } else if high_pass || freq_hz > sample_rate * 0.45 {
            // The whole steps' own section has its poles on the unit circle
            // at half the sample rate, and a resonance there never dies down.
            corner.pair(damping, None)
        } else {
            crate::design::cascade::lowpass_s2_proq4(freq_hz, SQRT_2 / damping, sample_rate)
        });
    }
    if odd {
        sections.push(corner.single(zero));
    }
    sections
}

/// The corner a cut's sections share, normalised to 1 in the analog design.
struct Corner {
    /// In radians a sample.
    omega: f64,
    /// Where the bilinear transform needs it, so it lands on `omega`.
    warped: f64,
    high_pass: bool,
}

impl Corner {
    fn new(freq_hz: f64, sample_rate: f64, high_pass: bool) -> Self {
        let omega = std::f64::consts::TAU * freq_hz / sample_rate;
        Self {
            omega,
            warped: (0.5 * omega).tan(),
            high_pass,
        }
    }

    /// Two poles `s^2 + damping s + 1`, over two zeros at the far end, one
    /// of them moved to `zero` when there is one.
    fn pair(&self, damping: f64, zero: Option<f64>) -> Coeffs {
        let zero = zero.unwrap_or(0.0);
        if self.high_pass {
            // s (s + zero), bilinear.
            let k = self.warped;
            let a0 = k.mul_add(k + damping, 1.0);
            return [
                1.0,
                2.0 * (k * k - 1.0) / a0,
                k.mul_add(k - damping, 1.0) / a0,
                zero.mul_add(k, 1.0) / a0,
                -2.0 / a0,
                zero.mul_add(-k, 1.0) / a0,
            ];
        }
        let half = 0.5 * damping * self.omega;
        let turn = (0.25 * damping).mul_add(-damping, 1.0);
        let swing = if turn >= 0.0 {
            (turn.sqrt() * self.omega).cos()
        } else {
            ((-turn).sqrt() * self.omega).cosh()
        };
        let a1 = -2.0 * (-half).exp() * swing;
        let a2 = (-2.0 * half).exp();
        self.matched(a1, a2, |w| {
            let bottom = (1.0 - w * w).mul_add(1.0 - w * w, (damping * w).powi(2));
            (zero * w).mul_add(zero * w, 1.0) / bottom
        })
    }

    /// One pole at the corner, over one zero at `zero`.
    fn single(&self, zero: f64) -> Coeffs {
        if self.high_pass {
            let k = self.warped;
            let a0 = 1.0 + k;
            return [1.0, (k - 1.0) / a0, 0.0, zero.mul_add(k, 1.0) / a0, zero.mul_add(k, -1.0) / a0, 0.0];
        }
        self.matched(-(-self.omega).exp(), 0.0, |w| (zero * w).mul_add(zero * w, 1.0) / w.mul_add(w, 1.0))
    }

    /// A numerator for these poles that gives the analog `power` (the square
    /// of the magnitude, at a frequency in corners) at DC, at the corner and
    /// at half the sample rate, where the bilinear transform would give
    /// nothing at all.
    fn matched(&self, a1: f64, a2: f64, power: impl Fn(f64) -> f64) -> Coeffs {
        let high = (0.5 * self.omega).sin().powi(2);
        let low = 1.0 - high;
        let mid = 4.0 * low * high;
        let bottom = [(1.0 + a1 + a2).powi(2), (1.0 - a1 + a2).powi(2), -4.0 * a2];
        let dc = bottom[0] * power(0.0);
        let top = bottom[1] * power(std::f64::consts::PI / self.omega);
        let here = power(1.0) * (bottom[0] * low + bottom[1] * high + bottom[2] * mid);
        let bend = (here - dc * low - top * high) / mid;
        let half = 0.5 * (dc.sqrt() + top.sqrt());
        let b0 = 0.5 * (half + half.mul_add(half, bend).max(0.0).sqrt());
        [1.0, a1, a2, b0, 0.5 * (dc.sqrt() - top.sqrt()), -bend / (4.0 * b0)]
    }
}

/// The ladder that supplies a slope shallower than one pole.
///
/// `fraction` is the part of the order beyond the integer sections, in the
/// range 0..1; `high_pass` puts the extra roll-off below the corner (a low
/// cut) rather than above it (a high cut). A fraction of zero returns
/// pass-throughs, so a caller can always cascade these without branching.
///
/// The gain is normalised to unity in the pass band, so adding this to an
/// integer-order design changes its slope and not its level. From one pole up
/// [`cut`] is the better answer: this one rolls on past the corner's own fall
/// and doesn't know the Q.
#[must_use]
pub fn sections(freq_hz: f64, fraction: f64, sample_rate: f64, high_pass: bool) -> InlineVec<Coeffs> {
    let f = fraction.clamp(0.0, 1.0);
    if f <= 1.0e-6 {
        return inline_vec![crate::design::biquad::PASSTHROUGH; SECTION_COUNT];
    }

    // Each cell spans CELL_OCTAVES, with its pole and zero `f * CELL_OCTAVES`
    // apart — that separation is what sets the average rate.
    let separation = f * CELL_OCTAVES;
    // Cells have to stay inside the band the sample rate can represent. A
    // high cut cornered near Nyquist has nowhere above it to put a ladder, and
    // clamping the cells into the same place there produces a pre-warped
    // ratio that is enormous rather than a slope that is gentle.
    let ceiling = sample_rate * 0.45;
    // And below the band there is nothing left to attenuate; a cell under this
    // is pinned by `first_order`'s own clamp into a degenerate pass-through.
    let floor_hz: f64 = 5.0;
    let mut first_orders = InlineVec::with_capacity(CELLS);
    for cell in 0..CELLS {
        let (zero, pole) = if high_pass {
            // March down from the corner. Attenuate below, unity above: the
            // zero sits under the pole and the top asymptote stays at 1.
            let upper = freq_hz * (-(f64::from(i32::try_from(cell).unwrap_or(0))) * CELL_OCTAVES).exp2();
            let lower = upper * (-separation).exp2();
            if lower <= floor_hz {
                break;
            }
            (lower, upper)
        } else {
            // March up from the corner. Unity below, attenuate above: the
            // pole sits under the zero and the DC asymptote is normalised.
            let lower = freq_hz * (f64::from(i32::try_from(cell).unwrap_or(0)) * CELL_OCTAVES).exp2();
            let upper = lower * separation.exp2();
            // BOTH ends have to fit. Keeping a cell whose zero lands past
            // Nyquist does not give a gentler slope — the pre-warp pins the
            // zero at the edge and the pole/zero ratio comes out far larger
            // than the cell was meant to have.
            if upper >= ceiling {
                break;
            }
            (upper, lower)
        };
        first_orders.push(first_order(zero, pole, sample_rate, !high_pass));
    }
    if first_orders.is_empty() {
        return inline_vec![crate::design::biquad::PASSTHROUGH; SECTION_COUNT];
    }

    let mut out: InlineVec<Coeffs> = first_orders
        .chunks(2)
        .map(|pair| match pair {
            [a, b] => combine(*a, *b),
            [a] => combine(*a, [1.0, 0.0, 0.0]),
            _ => crate::design::biquad::PASSTHROUGH,
        })
        .collect();
    // A fixed section count keeps the caller's budget predictable.
    while out.len() < SECTION_COUNT {
        out.push(crate::design::biquad::PASSTHROUGH);
    }
    out
}

/// Bounded shapes need two bounded endpoints. Interpolate normalized SOS
/// coefficients, padding missing sections with pole-zero cancellation. The
/// Schur-stable region of a real monic second-order denominator is convex.
/// All-pass padding starts with a cancelling pair at Nyquist so reversing
/// the denominator remains an exact unit-magnitude numerator throughout.
pub(crate) fn interpolate(lower: &mut InlineVec<Coeffs>, upper: &[Coeffs], fraction: f64, allpass: bool) {
    let identity = |c: Coeffs| {
        if allpass {
            [1., 2., 1., 1., 2., 1.]
        } else {
            [1., c[1], c[2], 1., c[1], c[2]]
        }
    };
    for i in 0..lower.len().max(upper.len()) {
        let a = lower.get(i).copied().unwrap_or_else(|| identity(upper[i]));
        let b = upper.get(i).copied().unwrap_or_else(|| identity(a));
        let section = std::array::from_fn(|j| a[j] + fraction * (b[j] - a[j]));
        if let Some(slot) = lower.get_mut(i) {
            *slot = section;
        } else {
            lower.push(section);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::response::compute_magnitude_response;

    const SR: f64 = 48_000.0;

    /// Average dB/oct between two frequencies.
    ///
    /// `compute_magnitude_response` already returns decibels despite its name,
    /// so these are differences, not ratios.
    fn slope_db_per_oct(sos: &[Coeffs], lo: f64, hi: f64) -> f64 {
        let db = compute_magnitude_response(sos, &[lo, hi], SR);
        (db[1] - db[0]) / (hi / lo).log2()
    }

    /// The ladder delivers the rate it was asked for.
    #[test]
    fn a_fraction_gives_that_fraction_of_a_pole() {
        for f in [0.25f64, 0.5, 0.75] {
            let sos = sections(1000.0, f, SR, true);
            // Measured across the cells, below the corner.
            let got = slope_db_per_oct(&sos, 125.0, 1000.0);
            let want = 6.0 * f;
            assert!(
                (got - want).abs() < 1.0,
                "fraction {f} should roll at {want:.2} dB/oct, measured {got:.2}",
            );
        }
    }

    const Q_FLAT: f64 = 1.0;

    fn cut_db(q: f64, poles: f64, high_pass: bool, hz: f64) -> f64 {
        compute_magnitude_response(&cut(1000.0, q, poles, SR, high_pass), &[hz], SR)[0]
    }

    /// The corner is where a cut is 3 dB down, whatever its slope. The ladder
    /// on top of a whole order put it 5 dB down.
    #[test]
    fn the_corner_is_three_decibels_down_at_every_slope() {
        for tenth in 11..=119 {
            let poles = f64::from(tenth) / 10.0;
            for high_pass in [true, false] {
                let db = cut_db(Q_FLAT, poles, high_pass, 1000.0);
                assert!((db + 3.01).abs() < 0.03, "{poles} poles, high pass {high_pass}: {db:.2} dB");
            }
        }
    }

    /// Two octaves out, the slope is on its way from one step to the next.
    #[test]
    fn a_slope_between_two_steps_falls_between_them() {
        for step in 1..=5 {
            for (high_pass, hz) in [(true, 250.0), (false, 4000.0)] {
                let at = |part: f64| cut_db(Q_FLAT, f64::from(step) + part, high_pass, hz);
                let fall: Vec<f64> = [0.001, 0.25, 0.5, 0.75, 0.999].map(at).to_vec();
                assert!(fall.windows(2).all(|pair| pair[1] < pair[0]), "{step}: {fall:?}");
                assert!((fall[0] - fall[4] - 12.04).abs() < 0.6, "{step}: {fall:?}");
            }
        }
    }

    /// Turning the slope through a whole step moves nothing.
    #[test]
    fn a_slope_meets_the_whole_steps_on_both_sides() {
        use crate::design::{FilterType, design_filter};
        let hz = [100.0, 500.0, 900.0, 1100.0, 2000.0, 8000.0];
        for (kind, high_pass) in [(FilterType::Highpass, true), (FilterType::Lowpass, false)] {
            for order in 2..=6 {
                for q in [0.5, 1.0, 2.4] {
                    let whole = compute_magnitude_response(&design_filter(kind, 1000.0, q, 0.0, SR, order), &hz, SR);
                    for near in [-1.0e-4, 1.0e-4] {
                        let poles = f64::from(u32::try_from(order).unwrap()) + near;
                        let ours = compute_magnitude_response(&cut(1000.0, q, poles, SR, high_pass), &hz, SR);
                        for ((hz, whole), ours) in hz.iter().zip(&whole).zip(&ours) {
                            assert!(
                                (whole - ours).abs() < 0.3 || *whole < -45.0,
                                "{kind:?} order {order} Q {q} at {hz} Hz: {whole:.2} dB whole, {ours:.2} beside it"
                            );
                        }
                    }
                }
            }
        }
    }

    /// Q raises the corner by as much between two steps as on one.
    #[test]
    fn a_resonance_keeps_its_height_between_the_steps() {
        for poles in [2.25, 2.5, 3.5, 4.75, 5.5] {
            for high_pass in [true, false] {
                let lift = cut_db(4.0, poles, high_pass, 1000.0) - cut_db(Q_FLAT, poles, high_pass, 1000.0);
                assert!((lift - 12.04).abs() < 0.1, "{poles} poles: {lift:.2} dB");
            }
        }
    }

    /// A corner near half the sample rate, and any Q, stay stable.
    #[test]
    fn a_cut_is_stable_wherever_it_is_put() {
        for rate in [44_100.0, 48_000.0, 192_000.0] {
            for hz in [10.0, 1000.0, 15_000.0, 21_900.0, 30_000.0] {
                for q in [0.025, 1.0, 40.0] {
                    for poles in [1.01, 1.7, 2.3, 5.9, 11.5] {
                        for high_pass in [true, false] {
                            for [_, a1, a2, b0, b1, b2] in cut(hz, q, poles, rate, high_pass) {
                                assert!(
                                    a2.abs() < 1.0 && a1.abs() < 1.0 + a2,
                                    "{hz} Hz Q {q} {poles} poles at {rate}: {a1} {a2}"
                                );
                                assert!((b0 + b1 + b2).is_finite());
                            }
                        }
                    }
                }
            }
        }
    }

    /// Zero is transparent, so callers need no special case.
    #[test]
    fn a_zero_fraction_is_a_pass_through() {
        let sos = sections(1000.0, 0.0, SR, true);
        for db in compute_magnitude_response(&sos, &[50.0, 1000.0, 15_000.0], SR) {
            assert!(db.abs() < 1.0e-9, "expected 0 dB, got {db}");
        }
    }

    /// The pass band keeps its level — this only changes slope.
    ///
    /// Both directions, because they normalise at opposite ends. A low cut is
    /// unity above and falls below; a high cut is unity below and falls above.
    /// Leaving the high cut's DC asymptote unnormalised lifted its whole pass
    /// band by the ladder ratio, which measured as a flat +52 dB against the
    /// plugin on a preset whose filter shape was otherwise correct.
    #[test]
    fn the_pass_band_is_left_at_unity() {
        for db in compute_magnitude_response(&sections(1000.0, 0.6, SR, true), &[4000.0, 12_000.0], SR) {
            assert!(db.abs() < 0.5, "low cut pass band moved by {db:+.2} dB");
        }
        for db in compute_magnitude_response(&sections(1000.0, 0.6, SR, false), &[50.0, 250.0], SR) {
            assert!(db.abs() < 0.5, "high cut pass band moved by {db:+.2} dB");
        }
    }

    /// A corner near Nyquist has nowhere to put a ladder, and says so quietly.
    ///
    /// The cells march upward for a high cut. Cornered at 15.6 kHz on a 48 kHz
    /// rate they run past Nyquist immediately, and clamping them all into the
    /// same place makes the pre-warped pole/zero ratio enormous — a gentle
    /// slope turning into tens of decibels of flat gain.
    #[test]
    fn a_corner_near_nyquist_adds_nothing_rather_than_exploding() {
        let sos = sections(15_626.0, 0.67, SR, false);
        for db in compute_magnitude_response(&sos, &[100.0, 1000.0, 10_000.0, 20_000.0], SR) {
            assert!(db.abs() < 6.0, "a ladder with no room must stay small, got {db:+.2} dB",);
        }
    }

    /// A high cut rolls off upward instead.
    #[test]
    fn a_high_cut_ladder_falls_above_the_corner() {
        let sos = sections(1000.0, 0.5, SR, false);
        let got = slope_db_per_oct(&sos, 1000.0, 8000.0);
        assert!(
            (got + 3.0).abs() < 1.0,
            "a 0.5 fraction high cut should fall at -3 dB/oct, measured {got:.2}",
        );
    }
}
