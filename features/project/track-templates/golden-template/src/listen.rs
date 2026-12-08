//! What preparing finds by listening, as pure functions over samples:
//! old Studio's, ported with their constants (now the file's).
//!
//! - [`take_peaks`] and [`level`]: a track's level for gain staging
//!   (`gain_stage::level`, `engine-runtime/src/client/gain_stage.rs:143`).
//! - [`floor_db`] and [`gate_threshold`]: a gate's threshold from its
//!   triggers (`mix_chains.rs:915`).
//! - [`KWeighting`] and [`short_term_max`]: the kit's loudest 3 s
//!   (`dsp-core/src/audio/loudness.rs`, `gain_stage.rs:558`).
//! - [`hits`] and [`fundamental`]: a drum's fundamental
//!   (`engine-core/src/fundamental.rs`).

use crate::file::{Fundamental, GainStaging, Gates, KitLoudness};

/// A take's peaks as old Studio read them for gain staging and gates
/// (`take_peaks`, `daw/standalone/src/peak.rs:43`): one point per `block`
/// samples of the take, each the loudest of the source's peak cache over
/// that span (REAPER's `.reapeaks` ladder, `dawfile-reaper/src/reapeaks.rs`:
/// its finest level `rate / 300` samples a peak, each peak's max and min as
/// 16-bit, the span widened to whole peaks), or of the samples themselves
/// where the span is under one peak. `source` is the whole source at
/// `rate`; the take plays `length` seconds of it from `offset` seconds.
pub fn take_peaks(source: &[Vec<f32>], rate: u32, offset: f64, length: f64, block: u32) -> Vec<f64> {
    let rate_f = f64::from(rate);
    let frames = source.iter().map(Vec::len).min().unwrap_or(0);
    if rate == 0 || length <= 0.0 || frames == 0 {
        return Vec::new();
    }
    let per = (rate as usize / 300).max(1);
    let quantize = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0) as i16;
    // The finest level: per channel, (max, min) of each `per` frames.
    let fine: Vec<Vec<(i16, i16)>> = source
        .iter()
        .map(|channel| {
            channel[..frames]
                .chunks(per)
                .map(|chunk| {
                    let (max, min) = chunk.iter().fold((f32::MIN, f32::MAX), |(mx, mn), v| (mx.max(*v), mn.min(*v)));
                    (quantize(max), quantize(min))
                })
                .collect()
        })
        .collect();
    let block_secs = f64::from(block.max(1)) / rate_f;
    let blocks = (length / block_secs).ceil() as usize;
    (0..blocks)
        .map(|b| {
            let t0 = b as f64 * block_secs;
            let t1 = (t0 + block_secs).min(length);
            let (a, z) = ((offset + t0) * rate_f, (offset + t1) * rate_f);
            let lo = a.max(0.0).floor() as usize;
            let hi = (z.ceil() as usize).min(frames);
            if lo >= hi {
                return 0.0;
            }
            let mut loudest = 0.0_f64;
            for (c, channel) in source.iter().enumerate() {
                let (min, max) = if hi - lo >= per {
                    // Folded from the cache: every peak the span touches.
                    let (first, last) = (lo / per, hi.div_ceil(per).min(fine[c].len()).max(lo / per));
                    let (mx, mn) = fine[c][first..last]
                        .iter()
                        .fold((i16::MIN, i16::MAX), |(mx, mn), (pmax, pmin)| (mx.max(*pmax), mn.min(*pmin)));
                    // In f32, as the cache's reader divides (`PeakLevel::pair`).
                    if mx < mn {
                        (0.0, 0.0)
                    } else {
                        (f64::from(f32::from(mn) / 32767.0), f64::from(f32::from(mx) / 32767.0))
                    }
                } else {
                    let span = &channel[lo..hi];
                    let (mx, mn) = span.iter().fold((f32::MIN, f32::MAX), |(mx, mn), v| (mx.max(*v), mn.min(*v)));
                    (f64::from(mn), f64::from(mx))
                };
                loudest = loudest.max(max.max(0.0)).max(-min.min(0.0));
            }
            loudest
        })
        .collect()
}

/// A track's level, dB: the loudest point in each window, those within
/// `hit_range_db` of the loudest, their `percentile` (nearest rank, rounded
/// down). `step` is a point's length in seconds. None when silent.
pub fn level(points: &[f64], step: f64, staging: &GainStaging) -> Option<f64> {
    if step <= 0.0 {
        return None;
    }
    // In whole nanoseconds, as old Studio divided them.
    let window = (staging.window_ms * 1_000_000.0) as u128;
    let point = (step * 1_000_000_000.0) as u128;
    let per = window.checked_div(point).map_or(1, |per| per as usize).max(1);
    let windows: Vec<f64> = points.chunks(per).map(|w| w.iter().fold(0.0_f64, |p, x| p.max(x.abs()))).collect();
    let loudest = windows.iter().copied().fold(0.0_f64, f64::max);
    if loudest <= 0.0 {
        return None;
    }
    let floor = loudest * 10.0_f64.powf(-staging.hit_range_db / 20.0);
    let mut hits: Vec<f64> = windows.into_iter().filter(|w| *w >= floor).collect();
    hits.sort_by(f64::total_cmp);
    let tenths = (staging.percentile * 10.0).round() as usize;
    let at = hits.len().saturating_sub(1).saturating_mul(tenths) / 10;
    hits.get(at.min(hits.len().saturating_sub(1))).map(|peak| 20.0 * peak.log10())
}

/// A track's floor, dB: its points' `percentile` (rounded down), or -120.
pub fn floor_db(points: &[f64], percentile: f64) -> f64 {
    let mut sorted: Vec<f64> = points.iter().map(|p| p.abs()).collect();
    sorted.sort_by(f64::total_cmp);
    let fifths = (1.0 / percentile).round().max(1.0) as usize;
    let at = sorted.len().saturating_sub(1) / fifths;
    sorted.get(at).filter(|p| **p > 0.0).map_or(-120.0, |p| 20.0 * p.log10())
}

/// A gate's threshold from its triggers' (level, floor): the quietest
/// trigger's level less `under-hits-db`, at least `over-floor-db` over the
/// loudest floor, at most `over-floor-db` under the hits. Triggers far
/// under the loudest, or dead, don't count. None: no trigger counts.
pub fn gate_threshold(levels: &[(f64, f64)], gates: &Gates) -> Option<f64> {
    let loudest = levels.iter().map(|(h, _)| *h).fold(f64::NEG_INFINITY, f64::max);
    let (hits, floor) = levels
        .iter()
        .copied()
        .filter(|(h, _)| *h >= loudest - gates.under_hits_db && *h >= gates.dead_trigger_db)
        .reduce(|(h, f), (h2, f2)| (h.min(h2), f.max(f2)))?;
    Some(
        (hits - gates.under_hits_db)
            .max(floor + gates.over_floor_db)
            .min(hits - gates.over_floor_db),
    )
}

/// BS.1770's K-weighting, one channel (old Studio's `KWeightingFilter`,
/// with its constants: the analog prototype at full precision).
#[derive(Debug, Clone, Default)]
pub struct KWeighting {
    b1: [f64; 3],
    a1: [f64; 2],
    z1: [f64; 2],
    b2: [f64; 3],
    a2: [f64; 2],
    z2: [f64; 2],
}

impl KWeighting {
    pub fn new(rate: f64) -> KWeighting {
        use std::f64::consts::PI;
        let (f0, q) = (1_681.974_450_955_533, 0.707_175_236_955_419_6);
        let vh = 10f64.powf(3.999_843_853_973_347 / 20.0);
        let vb = vh.powf(0.499_666_774_154_541_6);
        let k = (PI * f0 / rate).tan();
        let (k2, denom) = (k * k, 1.0 + k / q + k * k);
        let b1 = [
            (vh + vb * k / q + k2) / denom,
            2.0 * (k2 - vh) / denom,
            (vh - vb * k / q + k2) / denom,
        ];
        let a1 = [2.0 * (k2 - 1.0) / denom, (1.0 - k / q + k2) / denom];
        let (f0, q) = (38.135_470_876_024_44, 0.500_327_037_323_877_3);
        let k = (PI * f0 / rate).tan();
        let (k2, denom) = (k * k, 1.0 + k / q + k * k);
        KWeighting {
            b1,
            a1,
            z1: [0.0; 2],
            b2: [1.0, -2.0, 1.0],
            a2: [2.0 * (k2 - 1.0) / denom, (1.0 - k / q + k2) / denom],
            z2: [0.0; 2],
        }
    }

    pub fn tick(&mut self, input: f64) -> f64 {
        let out1 = self.b1[0] * input + self.z1[0];
        self.z1[0] = self.b1[1] * input - self.a1[0] * out1 + self.z1[1];
        self.z1[1] = self.b1[2] * input - self.a1[1] * out1;
        let out2 = self.b2[0] * out1 + self.z2[0];
        self.z2[0] = self.b2[1] * out1 - self.a2[0] * out2 + self.z2[1];
        self.z2[1] = self.b2[2] * out1 - self.a2[1] * out2;
        out2
    }
}

/// The K-weighted energy and frame count of each block of a stereo render.
pub fn block_energies(left: &[f32], right: &[f32], rate: f64, block: usize) -> Vec<(f64, usize)> {
    let mut filters = [KWeighting::new(rate), KWeighting::new(rate)];
    let frames = left.len().max(right.len());
    let block = block.max(1);
    (0..frames.div_ceil(block))
        .map(|n| {
            let mut energy = 0.0;
            // A block runs whole: past the end it's silence.
            for at in n * block..(n + 1) * block {
                for (filter, channel) in filters.iter_mut().zip([left, right]) {
                    let weighted = filter.tick(f64::from(channel.get(at).copied().unwrap_or(0.0)));
                    energy += weighted * weighted;
                }
            }
            (energy, block)
        })
        .collect()
}

/// The loudest short-term loudness, LUFS: blocks summed in pairs to steps,
/// `window-steps` steps to a window.
pub fn short_term_max(sums: &[(f64, usize)], loudness: &KitLoudness) -> Option<f64> {
    let steps: Vec<(f64, usize)> = sums
        .chunks(2)
        .map(|c| c.iter().fold((0.0, 0_usize), |(s, n), (a, b)| (s + a, n + b)))
        .collect();
    let window = (loudness.window_steps as usize).min(steps.len()).max(1);
    steps
        .windows(window)
        .filter_map(|w| {
            let (energy, frames) = w.iter().fold((0.0, 0_usize), |(s, n), (a, b)| (s + a, n + b));
            (energy > 0.0 && frames > 0).then(|| 10.0_f64.mul_add((energy / frames as f64).log10(), -0.691))
        })
        .reduce(f64::max)
}

/// Mono `samples` at `from` Hz read at `to` Hz: each output sample the mean
/// of the input samples it covers (old Studio read through REAPER's
/// accessor, whose resampler this approximates).
pub fn resampled(samples: &[f64], from: f64, to: f64) -> Vec<f64> {
    if (from - to).abs() < f64::EPSILON {
        return samples.to_vec();
    }
    let ratio = from / to;
    let count = (samples.len() as f64 / ratio).ceil() as usize;
    (0..count)
        .map(|n| {
            let (a, b) = ((n as f64 * ratio) as usize, (((n + 1) as f64 * ratio) as usize).min(samples.len()));
            if b > a {
                samples[a..b].iter().sum::<f64>() / (b - a) as f64
            } else {
                samples.get(a).copied().unwrap_or(0.0)
            }
        })
        .collect()
}

/// When a trigger hits, seconds: its envelope (`onset-rate`) over
/// `hit-under-db` under its loudest, one hit per `refractory-ms`.
/// `items` are (start seconds, mono samples at `rate`, gain).
pub fn hits(items: &[(f64, Vec<f64>, f64)], rate: f64, found: &Fundamental) -> Vec<f64> {
    let envelopes: Vec<(f64, Vec<f64>)> = items
        .iter()
        .map(|(start, samples, gain)| {
            (
                *start,
                resampled(samples, rate, found.onset_rate)
                    .iter()
                    .map(|s| (s * gain).abs())
                    .collect(),
            )
        })
        .collect();
    let loudest = envelopes.iter().flat_map(|(_, e)| e.iter().copied()).fold(0.0_f64, f64::max);
    if loudest <= 0.0 {
        return Vec::new();
    }
    let threshold = loudest * 10_f64.powf(-found.hit_under_db / 20.0);
    let refractory = found.refractory_ms / 1000.0;
    let mut out = Vec::new();
    for (start, envelope) in envelopes {
        let mut last = f64::NEG_INFINITY;
        let mut at = 0.0;
        for value in envelope {
            let time = start + at;
            at += 1.0 / found.onset_rate;
            if time - last < refractory {
                continue;
            }
            if value >= threshold {
                out.push(time);
                last = time;
            }
        }
    }
    out
}

/// A drum's fundamental, Hz: the strongest peak between `low` and `high` of
/// the summed magnitude spectra of `sources` (mono at `found.rate`, from 0
/// s) in a window after each of (at most `most-hits`) `hits`, refined on
/// log magnitudes.
pub fn fundamental(hits: &[f64], sources: &[Vec<f64>], low: f64, high: f64, found: &Fundamental) -> Option<f64> {
    let window = found.window as usize;
    let step = hits.len().div_ceil(found.most_hits as usize).max(1);
    let mut planner = realfft::RealFftPlanner::<f64>::new();
    let fft = planner.plan_fft_forward(window);
    let mut spectrum = fft.make_output_vec();
    let mut total = vec![0.0; spectrum.len()];
    let hann: Vec<f64> = (0..window)
        .map(|i| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / window as f64).cos())
        .collect();
    let mut counted = 0;
    for hit in hits.iter().step_by(step) {
        let from = ((hit + found.after_attack_ms / 1000.0) * found.rate).round() as usize;
        let mut sum = vec![0.0; window];
        let mut heard = false;
        for source in sources {
            let Some(span) = source.get(from..from + window) else { continue };
            for (s, v) in sum.iter_mut().zip(span) {
                *s += v;
            }
            heard = true;
        }
        if !heard {
            continue;
        }
        let mean = sum.iter().sum::<f64>() / window as f64;
        let mut input: Vec<f64> = sum.iter().zip(&hann).map(|(s, w)| (s - mean) * w).collect();
        if fft.process(&mut input, &mut spectrum).is_err() {
            continue;
        }
        for (t, c) in total.iter_mut().zip(&spectrum) {
            *t += c.norm();
        }
        counted += 1;
    }
    if counted == 0 {
        return None;
    }
    let bin = found.rate / window as f64;
    let (first, last) = (((low / bin).ceil() as usize).max(1), (high / bin).floor() as usize);
    let (at, _) = total
        .iter()
        .enumerate()
        .take(last + 1)
        .skip(first)
        .filter(|(i, m)| total.get(i - 1).is_some_and(|l| *m > l) && total.get(i + 1).is_some_and(|r| *m > r))
        .max_by(|a, b| a.1.total_cmp(b.1))?;
    let log = |i: usize| total.get(i).map_or(0.0, |m| m.max(1e-12).ln());
    let (left, centre, right) = (log(at - 1), log(at), log(at + 1));
    let curve = left - 2.0 * centre + right;
    let offset = if curve.abs() > 1e-12 {
        (0.5 * (left - right) / curve).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    Some((at as f64 + offset) * bin)
}
