//! A quiet place to cut.

use crate::frames::clean;

/// The nearest quiet zero crossing within `reach` seconds of `at`, seconds.
///
/// Every crossing is weighed by how far it is and how loud the millisecond
/// around it is against the rest of the reach. With no crossing there, the
/// sample nearest to zero.
#[must_use]
pub fn zero_near(samples: &[f32], rate: f64, at: f64, reach: f64) -> f64 {
    if !crate::readable(samples, rate) || !at.is_finite() {
        return at;
    }
    let last = samples.len() - 1;
    let middle = ((at.max(0.0) * rate).round() as usize).min(last);
    let reach = ((reach.max(0.0) * rate).round() as usize).min(samples.len());
    let (from, to) = (middle.saturating_sub(reach), (middle + reach).min(last));
    let around = ((rate * 0.0005) as usize).max(1);
    let loud = |i: usize| {
        let piece = &samples[i.saturating_sub(around)..(i + around).min(last) + 1];
        (piece.iter().map(|s| clean(*s).powi(2)).sum::<f64>() / piece.len() as f64).sqrt()
    };
    let peak = samples[from..=to].iter().map(|s| clean(*s).abs()).fold(0.0, f64::max);
    if peak <= 0.0 {
        return middle as f64 / rate;
    }
    let weigh = |i: usize| i.abs_diff(middle) as f64 / reach.max(1) as f64 + 2.0 * loud(i) / peak;
    let crossing = (from..=to)
        .filter(|i| {
            let here = clean(samples[*i]);
            here == 0.0 || (*i > 0 && (clean(samples[i - 1]) < 0.0) != (here < 0.0))
        })
        .map(|i| {
            // Of the two samples a crossing is between, the one nearer zero.
            let before = i.saturating_sub(1).max(from);
            if clean(samples[before]).abs() < clean(samples[i]).abs() {
                before
            } else {
                i
            }
        })
        .min_by(|a, b| weigh(*a).total_cmp(&weigh(*b)));
    let quietest = || (from..=to).min_by(|a, b| clean(samples[*a]).abs().total_cmp(&clean(samples[*b]).abs()));
    crossing.or_else(quietest).unwrap_or(middle) as f64 / rate
}
