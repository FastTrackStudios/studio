//! The few `f64` functions a taper needs that `core` lacks. A copy of
//! `automation`'s and `tempo-map`'s (a contract may not depend on `libm`:
//! `contract-allow`); adding `libm` to `contract-allow` would let all three go.

/// The largest whole number not above `x`. `x` is within an `i64`'s range
/// wherever the map calls it (bar and beat counts).
pub(crate) fn floor(x: f64) -> f64 {
    let whole = x as i64 as f64;
    if whole > x { whole - 1.0 } else { whole }
}

/// The nearest whole number, halves away from zero.
pub(crate) fn round(x: f64) -> f64 {
    if x < 0.0 { -floor(-x + 0.5) } else { floor(x + 0.5) }
}

const LN_2: f64 = core::f64::consts::LN_2;

/// The natural logarithm of a positive, finite `x`.
pub(crate) fn ln(x: f64) -> f64 {
    // x = m · 2^e with m in [√½, √2), then ln m = 2·atanh((m − 1)/(m + 1)).
    let bits = x.to_bits();
    let mut exponent = ((bits >> 52) & 0x7ff) as i64 - 1023;
    let mut mantissa = f64::from_bits((bits & 0x000f_ffff_ffff_ffff) | (1023 << 52));
    if mantissa > core::f64::consts::SQRT_2 {
        mantissa /= 2.0;
        exponent += 1;
    }
    let s = (mantissa - 1.0) / (mantissa + 1.0);
    let s2 = s * s;
    let (mut term, mut sum) = (s, 0.0);
    for n in 0..24 {
        sum += term / f64::from(2 * n + 1);
        term *= s2;
    }
    2.0 * sum + exponent as f64 * LN_2
}

/// e to the `y`, for `y` well inside ±700.
pub(crate) fn exp(y: f64) -> f64 {
    // y = k·ln 2 + r, |r| ≤ ½ ln 2, then e^r by its series and 2^k by bits.
    let k = floor(y / LN_2 + 0.5);
    let r = y - k * LN_2;
    let (mut term, mut sum) = (1.0, 1.0);
    for n in 1..24 {
        term *= r / f64::from(n);
        sum += term;
    }
    sum * f64::from_bits(((k as i64 + 1023) as u64) << 52)
}

/// `base` to the power `exponent`, for a non-negative `base`.
pub(crate) fn powf(base: f64, exponent: f64) -> f64 {
    if base == 0.0 {
        return if exponent == 0.0 { 1.0 } else { 0.0 };
    }
    exp(exponent * ln(base))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floor_rounds_down_on_both_sides_of_zero() {
        assert_eq!((floor(2.7), floor(-2.3), floor(3.0), floor(-0.0)), (2.0, -3.0, 3.0, 0.0));
    }

    #[test]
    fn powf_agrees_with_std_over_the_ranges_used() {
        extern crate std;
        let bases = [0.0, 1e-9, 0.001, 0.25, 0.5, 0.999, 1.0, 1.5, 2.0, 4.0, 12.0, 1_999_999.0];
        let exponents = [0.0, 0.5, 0.85, 1.0, 2.0, 3.0, 7.5, 13.0, -1.0, -0.5];
        for base in bases {
            for exponent in exponents {
                if base == 0.0 && exponent < 0.0 {
                    continue;
                }
                let (got, want) = (powf(base, exponent), std::primitive::f64::powf(base, exponent));
                assert!(
                    (got - want).abs() <= want.abs() * 1e-13 + 1e-300,
                    "{base}^{exponent}: {got} vs {want}"
                );
            }
        }
    }
}

const LN_10: f64 = core::f64::consts::LN_10;

/// A positive gain in dB.
pub(crate) fn decibels(gain: f64) -> f64 {
    20.0 * ln(gain) / LN_10
}

/// The gain `decibels` names.
pub(crate) fn gain(decibels: f64) -> f64 {
    exp(decibels * LN_10 / 20.0)
}
