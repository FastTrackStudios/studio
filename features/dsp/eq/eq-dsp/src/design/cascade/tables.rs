//! Decoded coefficient tables, and the pre-warp they feed.

use crate::inline::{InlineVec, inline_vec};

use super::{notch_analog_sections, notch_inner_pair};

/// The Bandpass cascade's analog denominators, (`a1_sec`, `a2_sec`) per
/// section, at any Q.
///
/// Sections come in pairs, one the reciprocal of the other, tuned either
/// side of the centre by the same ratio. Slope 8 used to be read off four
/// captures (Q 0.5, 1, 4 and 10) with a straight line between them, which
/// breaks the pairing: between those Qs, and past them, the passband was
/// tens of dB off. The closed form gives the captures to five figures.
pub fn bp_cascade_for_q(slope: usize, q: f64) -> InlineVec<(f64, f64)> {
    if matches!(slope, 3 | 5 | 7 | 9) {
        use std::f64::consts::SQRT_2;
        let q_user = q.max(1e-6);
        let c_quartic = 2.0 + 2.0 / (q_user * q_user);
        let (angles, real_count) = lp_atoms_for_slope(slope);
        let mut sections = InlineVec::with_capacity(angles.len().saturating_mul(2).saturating_add(real_count));
        for &theta in angles {
            let b = -2.0 * SQRT_2 * theta.cos() / q_user;
            let (a1i, a2i) = notch_inner_pair(b, c_quartic);
            sections.push((a1i, a2i));
            sections.push((a1i / a2i, 1.0 / a2i));
        }
        for _ in 0..real_count {
            sections.push((SQRT_2 / q_user, 1.0));
        }
        return sections;
    }
    if slope == 4 {
        return notch_analog_sections(6, q);
    }
    if slope == 6 {
        use std::f64::consts::SQRT_2;
        let q_user = q.max(1e-6);
        let c_quartic = 2.0 + 2.0 / (q_user * q_user);
        let theta = 120.0_f64.to_radians();
        let b = -2.0 * SQRT_2 * theta.cos() / q_user;
        let (a1i, a2i) = notch_inner_pair(b, c_quartic);
        return inline_vec![(a1i, a2i), (a1i / a2i, 1.0 / a2i), (SQRT_2 / q_user, 1.0)];
    }
    notch_analog_sections(slope, q)
}

/// LP-prototype atoms per Pro-Q 4 slope index, for Bell / Notch / Bandpass at slope ≥ 4.
/// Returns (`complex_angles_radians`, `real_pole_count`).
///
/// Each "atom" produces two biquad sections via reciprocal-magnitude
/// doubling: pole-pair_high uses `gain_lin^(+1/(2·N))`, pole-pair_low uses
/// gain_lin^(-1/(2·N)), where N = total atom count (complex + real).
///
/// Captured from Pro-Q 4 BLT hook at gain≈0 dB / fc=1000 / Q=1.
/// See `docs/reports/proq4/re/complete_pipeline.md` §4 and
/// `bell_lp_prototype_captures.txt`.
#[must_use]
pub fn lp_atoms_for_slope(slope: usize) -> (&'static [f64], usize) {
    use std::f64::consts::PI;
    const A105: f64 = 105.0 * PI / 180.0;
    const A112_5: f64 = 112.5 * PI / 180.0;
    const A120: f64 = 120.0 * PI / 180.0;
    const A126: f64 = 126.0 * PI / 180.0;
    const A135: f64 = 135.0 * PI / 180.0;
    const A150: f64 = 150.0 * PI / 180.0;
    const A157_5: f64 = 157.5 * PI / 180.0;
    const A165: f64 = 165.0 * PI / 180.0;

    static A_S3: [f64; 1] = [A150];
    static A_S4: [f64; 1] = [A135];
    static A_S5: [f64; 1] = [A126];
    static A_S6: [f64; 1] = [A120];
    static A_S7: [f64; 2] = [A112_5, A157_5];
    static A_S8: [f64; 3] = [A105, A135, A165];
    static A_S9: [f64; 4] = [101.25 * PI / 180.0, 123.75 * PI / 180.0, 146.25 * PI / 180.0, 168.75 * PI / 180.0];

    match slope {
        1 | 2 => (&[], 1),
        3 => (&A_S3, 0),
        5 => (&A_S5, 1),
        6 => (&A_S6, 1),
        7 => (&A_S7, 0),
        8 => (&A_S8, 0),
        9 => (&A_S9, 0),
        _ => (&A_S4, 0),
    }
}
