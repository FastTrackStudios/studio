//! Where an attack starts, and how loud it gets.
//!
//! A gate fires once the attack is under way — a millisecond or two in,
//! later for a soft hit — and a trigger's spike crosses its threshold
//! part way up. Neither is where the sound *starts*, which is what a cut
//! has to stay in front of and what Quantize puts on the grid. So the
//! attack is found from its peak: the loudest sample just after the
//! detection, then back along a fine envelope to where it was still
//! under a tenth of that peak. A short, distinct beater click can
//! precede the low body by a few quiet milliseconds.

/// How far before the detection the attack's peak may be, seconds.
const BEFORE: f64 = 0.006;
/// How far after it, seconds. A struck sound peaks within a few ms.
const AFTER: f64 = 0.012;
/// The fine envelope's window, seconds.
const FINE: f64 = 0.0005;
/// How far back from the peak the start is looked for, seconds.
const RISE: f64 = 0.015;
/// The fraction of the peak the attack has risen past at its start.
const START: f32 = 0.1;
/// How long after a hit its peak is read, seconds.
const MEASURE: f64 = 0.010;

/// The loudest sample in `samples[from..to]` and where it is.
fn loudest(samples: &[f32], from: usize, to: usize) -> Option<(usize, f32)> {
    samples
        .get(from..to.min(samples.len()))?
        .iter()
        .enumerate()
        .fold(None, |best: Option<(usize, f32)>, (i, s)| {
            let s = s.abs();
            match best {
                Some((_, b)) if b >= s => best,
                _ => Some((i, s)),
            }
        })
        .map(|(i, s)| (from.saturating_add(i), s))
}

/// The sample where the attack detected at `at` starts.
///
/// Its peak is the loudest sample from [`BEFORE`] ahead of `at` to
/// [`AFTER`] after; the start is the latest sample before that peak
/// where a [`FINE`]-wide envelope is under a tenth of it, at most
/// [`RISE`] back. A separate beater click in that rise takes precedence. `at` itself when there is nothing there.
#[must_use]
pub fn attack_start(samples: &[f32], rate: f64, at: usize) -> usize {
    let from = at.saturating_sub(super::samples(BEFORE, rate));
    let to = at.saturating_add(super::samples(AFTER, rate));
    let Some((peak_at, peak)) = loudest(samples, from, to) else {
        return at;
    };
    if peak <= 0.0 {
        return at;
    }
    let window = super::samples(FINE, rate).max(1);
    let limit = peak_at.saturating_sub(super::samples(RISE, rate));
    let floor = START * peak;
    let mut i = peak_at;
    while i > limit {
        let lo = i.saturating_sub(window);
        let env = samples.get(lo..i).map_or(0.0, |w| w.iter().fold(0.0_f32, |m, s| m.max(s.abs())));
        if env < floor {
            let body = i.saturating_sub(window / 2);
            // A fast peak is already the attack. Only search before a
            // slower rise, and never beyond the original rise window.
            if peak_at - body >= super::samples(0.0015, rate) {
                return beater(samples, rate, limit, body, peak).unwrap_or(body);
            }
            return body;
        }
        i = i.saturating_sub(1);
    }
    limit
}

/// A short, isolated precursor, well above bleed but smaller than a
/// second full stroke. Require a quiet interval on both sides so that
/// the end of a sustained note cannot look like a click.
fn beater(mic: &[f32], rate: f64, limit: usize, body: usize, peak: f32) -> Option<usize> {
    let ms = |n| super::samples(n * 0.001, rate);
    let from = limit.max(body.saturating_sub(ms(8.)));
    let before = mic.get(from..body)?;
    let end = before.iter().rposition(|x| x.abs() >= START * peak)? + from + 1;
    if body - end < ms(1.) {
        return None;
    }
    let prior = limit.max(end.saturating_sub(ms(3.5)));
    let click = mic.get(prior..end)?;
    let start = prior + click.iter().position(|x| x.abs() >= START * peak)?;
    if start - prior < ms(1.) || end - start < ms(0.25) || end - start > ms(2.5) {
        return None;
    }
    let (_, level) = loudest(mic, start, end)?;
    (0.3 * peak..0.8 * peak)
        .contains(&level)
        .then(|| start.saturating_sub(ms(0.25)).max(limit))
}

/// The attack's peak: the loudest sample in the [`MEASURE`] from `at`,
/// linear.
#[must_use]
pub fn attack_peak(samples: &[f32], rate: f64, at: usize) -> f32 {
    loudest(samples, at, at.saturating_add(super::samples(MEASURE, rate))).map_or(0.0, |(_, s)| s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(i: usize) -> f32 {
        num_traits::ToPrimitive::to_f32(&i).unwrap()
    }

    #[test]
    fn a_short_click_before_the_body_starts_the_hit() {
        for rate in [44100., 48000., 96000.] {
            let ms = |n: f64| (rate * n / 1000.0).round() as usize;
            let detect = |level: f32, duration, gap| {
                let mut mic = vec![0.; ms(60.)];
                let end = ms(25. - gap);
                for i in 0..ms(duration) {
                    mic[end - ms(duration) + i] = if i % 2 == 0 { level } else { -level };
                }
                for i in 0..ms(20.) {
                    mic[ms(25.) + i] = (f(i) * std::f32::consts::TAU * 90. / rate as f32).sin();
                }
                attack_start(&mic, rate, ms(26.))
            };
            assert!(detect(0.45, 1.5, 4.).abs_diff(ms(19.5)) < ms(0.6));
            for start in [detect(0.15, 1.5, 4.), detect(0.45, 5., 4.), detect(0.45, 1.5, 9.)] {
                assert!(start.abs_diff(ms(25.)) < ms(0.6), "{start}");
            }
        }
    }

    #[test]
    fn the_start_is_before_where_a_gate_fires() {
        let rate = 48_000.0;
        let mut sig = vec![0.0_f32; 9_600];
        // A 2 ms linear rise from sample 4800 to a peak, then a decay.
        for i in 0..96 {
            sig[4_800 + i] = 0.5 * (f(i) / 96.0);
        }
        for i in 0..2_000 {
            sig[4_896 + i] = 0.5 * (-f(i) / 400.0).exp();
        }
        // A gate fires part way up.
        let start = attack_start(&sig, rate, 4_860);
        // At most half a fine window ahead of the true start, never after it.
        assert!((4_780..4_812).contains(&start), "{start}");
        assert!((attack_peak(&sig, rate, start) - 0.5).abs() < 1e-3);
    }
}
