//! The spectrum of a sound that's playing, as the points a panel draws: the
//! audio thread keeps the last samples in a [`Ring`], and the panel's thread
//! turns them into levels with a [`Levels`].

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use realfft::{RealFftPlanner, RealToComplex};

/// What a point reads where nothing was measured.
pub const SILENT_DB: f32 = -120.0;

/// `db` at `hz` (rising) as `points` levels from 20 Hz to 20 kHz, even in
/// octaves: the loudest of the bins a point covers, or, where the bins are
/// wider than the points, what a smooth line through them ([`between`]) reads
/// there.
#[must_use]
pub fn spread(hz: &[f32], db: &[f32], points: usize) -> Vec<f32> {
    let step = 1000_f32.powf(1.0 / points.saturating_sub(1).max(1) as f32);
    let half = step.sqrt();
    // A bin on the way from one neighbour to the other.
    let on_a_slope = |bin: usize| bin > 0 && bin + 1 < db.len() && (db[bin] - db[bin - 1]) * (db[bin + 1] - db[bin]) > 0.0;
    (0..points)
        .map(|point| {
            let at = 20.0 * step.powi(point as i32);
            let from = hz.partition_point(|f| *f < at / half);
            let to = hz.partition_point(|f| *f < at * half).min(db.len());
            match db.get(from..to).unwrap_or(&[]) {
                [] => between(hz, db, at).unwrap_or(SILENT_DB).max(SILENT_DB),
                [_] if on_a_slope(from) => between(hz, db, at).unwrap_or(db[from]).max(SILENT_DB),
                covered => covered.iter().copied().fold(SILENT_DB, f32::max),
            }
        })
        .collect()
}

/// The level at `at` on a line through every bin that has no corner. It rises
/// and falls only where the bins do, so it is never louder than the bins it
/// is between (Fritsch and Carlson's monotone cubic, with Butland's slopes).
/// `None` outside the bins.
fn between(hz: &[f32], db: &[f32], at: f32) -> Option<f32> {
    let high = hz.partition_point(|f| *f <= at);
    let low = high.checked_sub(1).filter(|_| high < db.len())?;
    let rise = |bin: usize| (db[bin + 1] - db[bin]) / (hz[bin + 1] - hz[bin]);
    let slope = |bin: usize| {
        if bin == 0 || bin + 1 == db.len() {
            return rise(bin.min(db.len() - 2));
        }
        let (before, after) = (rise(bin - 1), rise(bin));
        if before * after <= 0.0 {
            // A peak or a dip: level there.
            return 0.0;
        }
        let (left, right) = (hz[bin] - hz[bin - 1], hz[bin + 1] - hz[bin]);
        let (a, b) = (left + 2.0 * right, 2.0 * left + right);
        (a + b) / (a / before + b / after)
    };
    let wide = hz[high] - hz[low];
    let t = (at - hz[low]) / wide;
    let back = 1.0 - t;
    let from = db[low] * (1.0 + 2.0 * t) + slope(low) * wide * t;
    let to = db[high] * (1.0 + 2.0 * back) - slope(high) * wide * back;
    // Rounding too is kept between them: silence is silent. (Not `clamp`,
    // which panics on levels that are no number.)
    let (least, most) = (db[low].min(db[high]), db[low].max(db[high]));
    Some((from * back * back + to * t * t).max(least).min(most))
}

/// How many samples a spectrum is measured over at `rate`: about 40 ms, so
/// it tells the same tones apart at any rate.
#[must_use]
pub fn window(rate: f64) -> usize {
    ((rate.clamp(8_000.0, 768_000.0) * 0.03) as usize).next_power_of_two()
}

/// The last samples of one signal, written on the audio thread and read on
/// another. Neither waits: a read beside a write is a few samples askew.
#[derive(Debug)]
pub struct Ring {
    kept: Box<[AtomicU32]>,
    next: AtomicUsize,
}

impl Ring {
    /// Of the last `samples`, silent so far.
    #[must_use]
    pub fn new(samples: usize) -> Self {
        Self {
            kept: (0..samples.max(1)).map(|_| AtomicU32::new(0)).collect(),
            next: AtomicUsize::new(0),
        }
    }

    /// Real-time safe.
    pub fn keep(&self, samples: impl IntoIterator<Item = f32>) {
        let mut at = self.next.load(Ordering::Relaxed);
        for sample in samples {
            self.kept[at].store(sample.to_bits(), Ordering::Relaxed);
            at = (at + 1) % self.kept.len();
        }
        self.next.store(at, Ordering::Release);
    }

    /// Forget what was kept. Real-time safe.
    pub fn silence(&self) {
        for sample in &self.kept {
            sample.store(0, Ordering::Relaxed);
        }
    }

    /// What's kept, the oldest first.
    #[must_use]
    pub fn read(&self) -> Vec<f32> {
        let (new, old) = self.kept.split_at(self.next.load(Ordering::Acquire).min(self.kept.len()));
        old.iter().chain(new).map(|x| f32::from_bits(x.load(Ordering::Relaxed))).collect()
    }
}

/// Turns a [`Ring`] of [`window`] samples into a spectrum, off the audio
/// thread.
pub struct Levels {
    transform: Arc<dyn RealToComplex<f32>>,
    /// A Hann window, for a full-scale sine to read 0 dB.
    shape: Vec<f32>,
    /// The bins' frequencies.
    hz: Vec<f32>,
}

impl Levels {
    #[must_use]
    pub fn new(rate: f64) -> Self {
        let size = window(rate);
        let turn = core::f32::consts::TAU / size as f32;
        Self {
            transform: RealFftPlanner::new().plan_fft_forward(size),
            shape: (0..size).map(|i| (1.0 - (turn * i as f32).cos()) * 2.0 / size as f32).collect(),
            hz: (0..=size / 2).map(|bin| (bin as f64 * rate / size as f64) as f32).collect(),
        }
    }

    /// `points` levels, dB, from 20 Hz to 20 kHz even in octaves
    /// ([`spread`]).
    #[must_use]
    pub fn of(&self, ring: &Ring, points: usize) -> Vec<f32> {
        let mut samples = ring.read();
        samples.resize(self.shape.len(), 0.0);
        for (sample, shape) in samples.iter_mut().zip(&self.shape) {
            *sample *= shape;
        }
        let mut bins = self.transform.make_output_vec();
        if self.transform.process(&mut samples, &mut bins).is_err() {
            // The buffers are the transform's own sizes: it can't refuse them.
            return vec![SILENT_DB; points];
        }
        // An endless sample reads as 200 dB; one that's no number, as silent
        // (`spread`).
        let level = |power: f32| 10.0 * power.clamp(1e-12, 1e20).log10();
        let levels: Vec<f32> = bins.iter().map(|bin| level(bin.norm_sqr())).collect();
        spread(&self.hz, &levels, points)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_lands_on_its_point() {
        const POINTS: usize = 128;
        let hz: Vec<f32> = (0..1025).map(|i| i as f32 * 48_000.0 / 2048.0).collect();
        let mut db = vec![-90.0; hz.len()];
        db[43] = -6.0;
        let points = spread(&hz, &db, POINTS);
        assert_eq!(points.len(), POINTS);
        let loudest = (0..POINTS).max_by(|a, b| points[*a].total_cmp(&points[*b])).unwrap();
        let at = 20.0 * 1000_f32.powf(loudest as f32 / (POINTS - 1) as f32);
        assert!((at / hz[43] - 1.0).abs() < 0.06, "{at} Hz");
        assert!((points[loudest] + 6.0).abs() < 1e-3);
        assert!(spread(&[], &[], POINTS).iter().all(|v| *v == SILENT_DB));
    }

    #[test]
    fn a_low_end_is_a_smooth_line_through_its_bins() {
        let hz: Vec<f32> = (0..1025).map(|i| i as f32 * 48_000.0 / 2048.0).collect();
        let low = [-60.0, -31.0, -12.0, -30.0, -34.0, -20.0, -20.0, -47.0, -120.0, -44.0, -40.0];
        let db: Vec<f32> = (0..hz.len()).map(|bin| low.get(bin).copied().unwrap_or(-40.0)).collect();
        // Bin `bin`, and `hundredth`s of the way to the next.
        let line = |bin: usize, hundredth: f32| {
            let at = hz[bin] + (hz[bin + 1] - hz[bin]) * hundredth / 100.0;
            between(&hz, &db, at).expect("between two bins")
        };
        for bin in 1..9 {
            assert!((line(bin, 0.0) - db[bin]).abs() < 1e-3, "through bin {bin}");
            let (least, most) = (db[bin].min(db[bin + 1]), db[bin].max(db[bin + 1]));
            let up = if db[bin + 1] >= db[bin] { 1.0 } else { -1.0 };
            for i in 0..100 {
                let (now, next) = (line(bin, i as f32), line(bin, i as f32 + 0.99));
                assert!((least..=most).contains(&now), "not louder than its bins, nor softer");
                assert!((next - now) * up >= -1e-3, "one way");
            }
            // As steep before the bin as after it. (A straight line turns by
            // up to 1.5 dB in the same hundredth.)
            let (before, after) = (db[bin + 1] - line(bin, 99.0), line(bin + 1, 1.0) - db[bin + 1]);
            assert!((before - after).abs() < 0.1, "no corner at bin {}: {before} and {after}", bin + 1);
        }
        // Silence is silence all along, not a rounding above it.
        assert!(spread(&hz, &vec![SILENT_DB; hz.len()], 480).iter().all(|level| *level <= SILENT_DB));
        assert!(spread(&hz, &vec![f32::NAN; hz.len()], 480).iter().all(|level| *level <= SILENT_DB));
        // Drawn finer than the bins are, the loudest is the loudest bin.
        let points = spread(&hz, &db, 480);
        let loudest = points.iter().copied().fold(SILENT_DB, f32::max);
        assert!((loudest + 12.0).abs() < 1e-3, "{loudest}");
        // And nowhere does it jump more than the line's steepest: a bin's
        // whole fall, in the four points between 164 and 188 Hz.
        let jump = points.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(jump < 25.0, "{jump}");
    }

    #[test]
    fn a_ring_reads_as_the_same_spectrum_at_any_rate() {
        for rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let ring = Ring::new(window(rate));
            let tone = |i: usize| 0.5 * (core::f64::consts::TAU * 1_000.0 * i as f64 / rate).sin() as f32;
            ring.keep((0..3 * window(rate) / 2).map(tone));
            let levels = Levels::new(rate).of(&ring, 128);
            let loudest = (0..128).max_by(|a, b| levels[*a].total_cmp(&levels[*b])).unwrap();
            let at = 20.0 * 1000_f32.powf(loudest as f32 / 127.0);
            assert!((at / 1_000.0 - 1.0).abs() < 0.06, "{at} Hz at {rate}");
            assert!((levels[loudest] + 6.02).abs() < 1.5, "{} dB at {rate}", levels[loudest]);
            ring.silence();
            assert!(Levels::new(rate).of(&ring, 128).iter().all(|db| *db <= SILENT_DB));
        }
        // Nothing is heard above half the rate.
        let ring = Ring::new(window(22_050.0));
        ring.keep((0..window(22_050.0)).map(|i| if i % 2 == 0 { 0.5 } else { -0.5 }));
        assert_eq!(Levels::new(22_050.0).of(&ring, 128)[127], SILENT_DB);
    }
}
