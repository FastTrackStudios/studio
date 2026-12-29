//! What a panel draws of the compressor beside its meters: the spectra in,
//! out and at the detector (behind its level and EQ), loudness, the mean
//! beside the peak in the history, each band's gain reduction, and where an
//! automatic threshold lies. The audio thread measures it only while
//! somebody reads.

use super::{CompController, CompMeters, METER_HISTORY_LEN, Values};
use dsp_core::audio::loudness::KWeightingFilter;
use dsp_core::audio::spectrum::{self, Levels, Ring};
use dsp_core::audio::watched::Watched;
use dynamics_dsp::history::NO_LEVEL_DB;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

/// Points across a spectrum, 20 Hz to 20 kHz evenly in octaves.
pub const SPECTRUM_BINS: usize = 128;
/// How long one look keeps the audio thread measuring.
const LOOK_SECONDS: f64 = 0.7;
const SILENT_DB: f32 = spectrum::SILENT_DB;

/// Shared between the audio thread and a reader.
pub(crate) struct Live {
    watched: Watched,
    /// Whether what's here has been kept up since somebody began to look.
    /// If not it's from the last time, and no reader is told it.
    current: AtomicBool,
    input: Ring,
    output: Ring,
    key: Ring,
    /// dB: loudness in and out, the key's peak, the threshold in force.
    input_loudness: AtomicU32,
    output_loudness: AtomicU32,
    key_peak: AtomicU32,
    threshold: AtomicU32,
    /// Beside the meters' own history, at the same places.
    input_mean: [AtomicU32; METER_HISTORY_LEN],
    output_mean: [AtomicU32; METER_HISTORY_LEN],
    /// The place in the history measuring began at.
    since: AtomicUsize,
    /// Whether the last block went through the bands: bands just set may
    /// still wait for their latency, over an older reduction.
    banded: AtomicBool,
}

impl Live {
    pub fn new(rate: f64) -> Self {
        let ring = || Ring::new(spectrum::window(rate));
        let at = |db: f32| AtomicU32::new(db.to_bits());
        Self {
            watched: Watched::default(),
            current: AtomicBool::new(false),
            input: ring(),
            output: ring(),
            key: ring(),
            input_loudness: at(SILENT_DB),
            output_loudness: at(SILENT_DB),
            key_peak: at(SILENT_DB),
            threshold: at(0.0),
            input_mean: std::array::from_fn(|_| at(NO_LEVEL_DB)),
            output_mean: std::array::from_fn(|_| at(NO_LEVEL_DB)),
            since: AtomicUsize::new(0),
            banded: AtomicBool::new(false),
        }
    }

    pub fn is_watched(&self) -> bool {
        self.watched.is_watched()
    }

    /// The last block went through the bands or didn't; if it did, their
    /// reductions are told already.
    pub fn went_through_bands(&self, banded: bool) {
        self.banded.store(banded, Ordering::Release);
    }
}

/// No louder than a panel can draw, however broken a sample was.
const LOUDEST_DB: f64 = 200.0;

fn store(to: &AtomicU32, db: f64) {
    to.store((db.min(LOUDEST_DB) as f32).to_bits(), Ordering::Relaxed);
}

fn load(from: &AtomicU32) -> f32 {
    f32::from_bits(from.load(Ordering::Relaxed))
}

/// Momentary loudness (ITU-R BS.1770: K-weighted, over 400 ms), told
/// every 100 ms.
struct Loudness {
    weights: [KWeightingFilter; 2],
    /// The last four 100 ms of energy.
    steps: [f64; 4],
    step: usize,
    sum: f64,
    frames: usize,
    step_frames: usize,
}

impl Loudness {
    fn new(rate: f64) -> Self {
        let weight = || {
            let mut filter = KWeightingFilter::new();
            filter.update(rate);
            filter
        };
        Self {
            weights: [weight(), weight()],
            steps: [0.0; 4],
            step: 0,
            sum: 0.0,
            frames: 0,
            step_frames: ((rate * 0.1) as usize).max(1),
        }
    }

    fn reset(&mut self) {
        for filter in &mut self.weights {
            filter.reset();
        }
        self.steps = [0.0; 4];
        (self.sum, self.frames) = (0.0, 0);
    }

    fn hear(&mut self, left: &[f64], right: &[f64], to: &AtomicU32) {
        for (l, r) in left.iter().zip(right) {
            let [l, r] = [self.weights[0].tick(*l), self.weights[1].tick(*r)];
            self.sum += l.mul_add(l, r * r);
            self.frames += 1;
            if self.frames == self.step_frames {
                if !self.sum.is_finite() {
                    // One broken sample would stay in the filters for good.
                    self.reset();
                    continue;
                }
                self.steps[self.step] = self.sum / self.frames as f64;
                self.step = (self.step + 1) % self.steps.len();
                (self.sum, self.frames) = (0.0, 0);
                let mean = self.steps.iter().sum::<f64>() / self.steps.len() as f64;
                store(to, (10.0 * mean.max(1e-12).log10() - 0.691).max(f64::from(SILENT_DB)));
            }
        }
    }
}

/// Each side's energy in the history's newest point so far.
#[derive(Default)]
struct Energy {
    sums: [f64; 2],
    frames: usize,
}

impl Energy {
    fn hear(&mut self, left: &[f64], right: &[f64]) {
        for (sum, side) in self.sums.iter_mut().zip([left, right]) {
            *sum += side.iter().map(|x| x * x).sum::<f64>();
        }
        self.frames += left.len();
    }

    /// The louder side's mean (RMS) level.
    fn mean_db(&self) -> f64 {
        let mean = self.sums[0].max(self.sums[1]) / self.frames.max(1) as f64;
        (10.0 * mean.max(1e-12).log10()).max(f64::from(NO_LEVEL_DB))
    }
}

/// The audio thread's own part of the measuring.
pub(crate) struct Measuring {
    input: Loudness,
    output: Loudness,
    input_energy: Energy,
    output_energy: Energy,
}

fn middle<'a>(left: &'a [f64], right: &'a [f64]) -> impl Iterator<Item = f32> + 'a {
    left.iter().zip(right).map(|(l, r)| f64::midpoint(*l, *r) as f32)
}

impl Measuring {
    pub fn new(rate: f64) -> Self {
        Self {
            input: Loudness::new(rate),
            output: Loudness::new(rate),
            input_energy: Energy::default(),
            output_energy: Energy::default(),
        }
    }

    /// Nobody looks.
    pub fn rest(&self, meters: &CompMeters) {
        meters.live.current.store(false, Ordering::Relaxed);
    }

    /// What's about to be compressed, in a block that begins `begun`
    /// points of the history.
    pub fn enter(&mut self, meters: &CompMeters, begun: usize, left: &[f64], right: &[f64]) {
        let live = &meters.live;
        let places = meters.history.places(begun);
        let starts = !live.current.load(Ordering::Relaxed);
        if starts || begun > 0 {
            self.input_energy = Energy::default();
            self.output_energy = Energy::default();
        }
        if starts {
            self.input.reset();
            self.output.reset();
            for ring in [&live.input, &live.output, &live.key] {
                ring.silence();
            }
            for level in [&live.input_loudness, &live.output_loudness] {
                store(level, f64::from(SILENT_DB));
            }
            live.since.store(*places.start(), Ordering::Relaxed);
        }
        live.input.keep(middle(left, right));
        self.input.hear(left, right, &live.input_loudness);
        self.input_energy.hear(left, right);
        for place in places {
            store(&live.input_mean[place % METER_HISTORY_LEN], self.input_energy.mean_db());
        }
    }

    /// What left, before the meters move on in their history; what the
    /// detector heard (nothing where the bands have their own), and the
    /// threshold it was held against.
    pub fn leave(&mut self, meters: &CompMeters, begun: usize, left: &[f64], right: &[f64], key: &[f32], threshold_db: f64) {
        let live = &meters.live;
        live.output.keep(middle(left, right));
        self.output.hear(left, right, &live.output_loudness);
        self.output_energy.hear(left, right);
        for place in meters.history.places(begun) {
            store(&live.output_mean[place % METER_HISTORY_LEN], self.output_energy.mean_db());
        }
        let unheard = left.len().saturating_sub(key.len());
        live.key.keep(key.iter().copied().chain(std::iter::repeat_n(0.0, unheard)));
        let peak = key.iter().fold(1e-6_f32, |peak, x| peak.max(x.abs()));
        store(&live.key_peak, 20.0 * f64::from(peak).log10());
        store(&live.threshold, threshold_db);
        live.current.store(true, Ordering::Release);
        live.watched.played(left.len() as u32);
    }
}

/// One look at the compressor ([`Reader::read`]). Levels in dB.
#[derive(Debug, Clone, PartialEq)]
pub struct Readings {
    /// [`SPECTRUM_BINS`] levels each: after the compressor, before it, and
    /// what the detector hears. Bands have detectors of their own, so with
    /// bands on the last is silent.
    pub output: Vec<f32>,
    pub input: Vec<f32>,
    pub key: Vec<f32>,
    /// Momentary loudness, LUFS.
    pub input_loudness: f32,
    pub output_loudness: f32,
    /// The detector's key, its last block's peak.
    pub key_peak: f32,
    /// The threshold in force: as set, or where the program has put it.
    /// Bands put each its own; this is the one set.
    pub threshold: f32,
    /// The mean (RMS) level over each point of the meters' history, the
    /// oldest first.
    pub input_mean: Vec<f32>,
    pub output_mean: Vec<f32>,
    /// Each band's gain reduction (positive: turned down), 0 for one unused.
    pub band_reduction: [f32; 6],
    /// The panel's trace and how far it's turned down now, by their feeds'
    /// names.
    pub trace: Vec<(String, Vec<f64>)>,
}

impl Readings {
    /// Before anything is measured, with the threshold as set.
    fn nothing(threshold: f32, trace: Vec<(String, Vec<f64>)>) -> Self {
        let silent = || vec![SILENT_DB; SPECTRUM_BINS];
        let empty = || vec![NO_LEVEL_DB; METER_HISTORY_LEN];
        Self {
            output: silent(),
            input: silent(),
            key: silent(),
            input_loudness: SILENT_DB,
            output_loudness: SILENT_DB,
            key_peak: SILENT_DB,
            threshold,
            input_mean: empty(),
            output_mean: empty(),
            band_reduction: [0.0; 6],
            trace,
        }
    }

    /// These by the names a face's meters bind (`effect-schemas`).
    #[must_use]
    pub fn feeds(&self) -> Vec<(String, Vec<f64>)> {
        let wide = |values: &[f32]| values.iter().copied().map(f64::from).collect::<Vec<_>>();
        let mut feeds: Vec<(String, Vec<f64>)> = [
            ("spectrum", wide(&self.output)),
            ("spectrum_input", wide(&self.input)),
            ("spectrum_sidechain", wide(&self.key)),
            ("input_loudness", wide(&[self.input_loudness])),
            ("output_loudness", wide(&[self.output_loudness])),
            ("sidechain", wide(&[self.key_peak])),
            ("auto_threshold", wide(&[self.threshold])),
            ("input_mean_history", wide(&self.input_mean)),
            ("output_mean_history", wide(&self.output_mean)),
        ]
        .map(|(name, values)| (name.to_string(), values))
        .into();
        for (band, reduction) in self.band_reduction.iter().enumerate() {
            feeds.push((comp::band_id("band_reduction", band), vec![-f64::from(reduction.max(0.0))]));
        }
        feeds.extend(self.trace.iter().cloned());
        feeds
    }
}

/// Reads the compressor for a panel, off the audio thread. Each look keeps
/// the audio thread measuring for the next half second or so.
pub struct Reader {
    meters: Arc<CompMeters>,
    values: Box<dyn Fn() -> Values + Send + Sync>,
    rate: f64,
    levels: Levels,
}

impl Reader {
    /// The compressor now. The first look after a while finds nothing: it
    /// only starts the measuring.
    #[must_use]
    pub fn read(&self) -> Readings {
        let live = &self.meters.live;
        live.watched.look((LOOK_SECONDS * self.rate) as u32);
        let mut trace = self.meters.trace.feeds();
        let now = super::larger(self.meters.snapshot().reduction_db);
        trace.push(("gain_reduction".into(), vec![-f64::from(now.max(0.0))]));
        if !live.current.load(Ordering::Acquire) {
            return Readings::nothing((self.values)().0[super::THRESHOLD] as f32, trace);
        }
        let spectrum = |ring: &Ring| self.levels.of(ring, SPECTRUM_BINS);
        let next = self.meters.history.newest() + 1;
        let since = live.since.load(Ordering::Relaxed);
        let history = |of: &[AtomicU32; METER_HISTORY_LEN]| {
            (1..=METER_HISTORY_LEN)
                .rev()
                .map(|back| match next.checked_sub(back) {
                    Some(at) if at >= since => load(&of[at % METER_HISTORY_LEN]),
                    _ => NO_LEVEL_DB,
                })
                .collect()
        };
        let banded = live.banded.load(Ordering::Acquire);
        Readings {
            output: spectrum(&live.output),
            input: spectrum(&live.input),
            key: spectrum(&live.key),
            input_loudness: load(&live.input_loudness),
            output_loudness: load(&live.output_loudness),
            key_peak: load(&live.key_peak),
            threshold: load(&live.threshold),
            input_mean: history(&live.input_mean),
            output_mean: history(&live.output_mean),
            band_reduction: if banded { self.meters.bands.reductions() } else { [0.0; 6] },
            trace,
        }
    }
}

impl CompController {
    /// What a panel reads while it's open.
    #[must_use]
    pub fn reader(&self) -> Reader {
        let held = self.held.clone();
        let rate = *self.rate.lock();
        Reader {
            meters: self.meters(),
            values: Box::new(move || held.lock().0),
            levels: Levels::new(rate),
            rate,
        }
    }
}
