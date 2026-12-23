//! What a panel draws of the compressor beside its meters: the spectra in,
//! out and at the detector (behind its level and EQ), loudness, the mean
//! beside the peak in the history, each band's gain reduction, and where an
//! automatic threshold lies. The audio thread measures it only while
//! somebody reads.

use super::{CompController, CompMeters, METER_HISTORY_LEN, Values};
use dsp_core::audio::loudness::KWeightingFilter;
use dsp_core::audio::watched::Watched;
use dynamics_dsp::comp::CompChain;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// Points across a spectrum, 20 Hz to 20 kHz evenly in octaves.
pub const SPECTRUM_BINS: usize = 128;
/// Samples a spectrum is measured over.
const WINDOW: usize = 2048;
/// Frames one look keeps the audio thread measuring for.
const LOOK_FRAMES: u32 = 32_768;
const SILENT_DB: f32 = -120.0;
const NO_HISTORY_DB: f32 = -96.0;

/// The last [`WINDOW`] samples of one signal.
struct Ring {
    kept: Box<[AtomicU32]>,
    next: AtomicUsize,
}

impl Default for Ring {
    fn default() -> Self {
        Self {
            kept: (0..WINDOW).map(|_| AtomicU32::new(0)).collect(),
            next: AtomicUsize::new(0),
        }
    }
}

impl Ring {
    fn keep(&self, samples: impl Iterator<Item = f32>) {
        let mut at = self.next.load(Ordering::Relaxed);
        for sample in samples {
            self.kept[at].store(sample.to_bits(), Ordering::Relaxed);
            at = (at + 1) % WINDOW;
        }
        self.next.store(at, Ordering::Release);
    }

    fn silence(&self) {
        for sample in &self.kept {
            sample.store(0, Ordering::Relaxed);
        }
    }

    fn spectrum(&self, rate: f64) -> Vec<f32> {
        let from = self.next.load(Ordering::Acquire);
        let window: Vec<f32> = (0..WINDOW)
            .map(|at| f32::from_bits(self.kept[(from + at) % WINDOW].load(Ordering::Relaxed)))
            .collect();
        dynamics_dsp::comp::multiband::spectrum_of(&window, rate, SPECTRUM_BINS as u32)
    }
}

/// Shared between the audio thread and a reader.
pub(crate) struct Live {
    watched: Watched,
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
}

impl Default for Live {
    fn default() -> Self {
        let at = |db: f32| AtomicU32::new(db.to_bits());
        Self {
            watched: Watched::default(),
            input: Ring::default(),
            output: Ring::default(),
            key: Ring::default(),
            input_loudness: at(SILENT_DB),
            output_loudness: at(SILENT_DB),
            key_peak: at(SILENT_DB),
            threshold: at(0.0),
            input_mean: std::array::from_fn(|_| at(NO_HISTORY_DB)),
            output_mean: std::array::from_fn(|_| at(NO_HISTORY_DB)),
            since: AtomicUsize::new(0),
        }
    }
}

impl Live {
    pub fn is_watched(&self) -> bool {
        self.watched.is_watched()
    }
}

fn store(to: &AtomicU32, db: f64) {
    to.store((db as f32).to_bits(), Ordering::Relaxed);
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
                self.steps[self.step] = self.sum / self.frames as f64;
                self.step = (self.step + 1) % self.steps.len();
                (self.sum, self.frames) = (0.0, 0);
                let mean = self.steps.iter().sum::<f64>() / self.steps.len() as f64;
                store(to, (10.0 * mean.max(1e-12).log10() - 0.691).max(f64::from(SILENT_DB)));
            }
        }
    }
}

/// The audio thread's own part of the measuring.
pub(crate) struct Measuring {
    input: Loudness,
    output: Loudness,
    going: bool,
}

fn mean_db(left: &[f64], right: &[f64]) -> f64 {
    let square = |side: &[f64]| side.iter().map(|x| x * x).sum::<f64>() / side.len().max(1) as f64;
    (10.0 * square(left).max(square(right)).max(1e-12).log10()).max(f64::from(NO_HISTORY_DB))
}

fn middle<'a>(left: &'a [f64], right: &'a [f64]) -> impl Iterator<Item = f32> + 'a {
    left.iter().zip(right).map(|(l, r)| f64::midpoint(*l, *r) as f32)
}

impl Measuring {
    pub fn new(rate: f64) -> Self {
        Self {
            input: Loudness::new(rate),
            output: Loudness::new(rate),
            going: false,
        }
    }

    pub const fn rest(&mut self) {
        self.going = false;
    }

    /// What's about to be compressed.
    pub fn enter(&mut self, meters: &CompMeters, left: &[f64], right: &[f64]) {
        let live = &meters.live;
        let at = meters.write_pos.load(Ordering::Relaxed);
        if !self.going {
            self.going = true;
            self.input.reset();
            self.output.reset();
            for ring in [&live.input, &live.output, &live.key] {
                ring.silence();
            }
            live.since.store(at, Ordering::Relaxed);
        }
        live.input.keep(middle(left, right));
        self.input.hear(left, right, &live.input_loudness);
        store(&live.input_mean[at % METER_HISTORY_LEN], mean_db(left, right));
    }

    /// What left, before the meters move on in their history.
    pub fn leave(&mut self, meters: &CompMeters, left: &[f64], right: &[f64], chain: &CompChain) {
        let live = &meters.live;
        let at = meters.write_pos.load(Ordering::Relaxed);
        live.output.keep(middle(left, right));
        self.output.hear(left, right, &live.output_loudness);
        store(&live.output_mean[at % METER_HISTORY_LEN], mean_db(left, right));
        let key = chain.key_heard();
        live.key.keep(key.iter().copied());
        let peak = key.iter().fold(1e-6_f32, |peak, x| peak.max(x.abs()));
        store(&live.key_peak, 20.0 * f64::from(peak).log10());
        store(&live.threshold, chain.threshold_db());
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
    pub threshold: f32,
    /// The mean (RMS) level of each block of the meters' history, the
    /// oldest first.
    pub input_mean: Vec<f32>,
    pub output_mean: Vec<f32>,
    /// Each band's gain reduction (positive: turned down), 0 for one unused.
    pub band_reduction: [f32; 6],
}

impl Readings {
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
        feeds
    }
}

/// Reads the compressor for a panel, off the audio thread. Each look keeps
/// the audio thread measuring for the next half second or so.
pub struct Reader {
    meters: Arc<CompMeters>,
    values: Box<dyn Fn() -> Values + Send + Sync>,
    rate: f64,
}

impl Reader {
    /// The compressor now.
    #[must_use]
    pub fn read(&self) -> Readings {
        let live = &self.meters.live;
        live.watched.look(LOOK_FRAMES);
        let next = self.meters.write_pos.load(Ordering::Acquire);
        let since = live.since.load(Ordering::Relaxed);
        let history = |of: &[AtomicU32; METER_HISTORY_LEN]| {
            (1..=METER_HISTORY_LEN)
                .rev()
                .map(|back| match next.checked_sub(back) {
                    Some(at) if at >= since => load(&of[at % METER_HISTORY_LEN]),
                    _ => NO_HISTORY_DB,
                })
                .collect()
        };
        let bands = (self.values)().0[comp::WIDEBAND].round() as usize;
        let reductions = self.meters.bands.reductions();
        Readings {
            output: live.output.spectrum(self.rate),
            input: live.input.spectrum(self.rate),
            key: live.key.spectrum(self.rate),
            input_loudness: load(&live.input_loudness),
            output_loudness: load(&live.output_loudness),
            key_peak: load(&live.key_peak),
            threshold: load(&live.threshold),
            input_mean: history(&live.input_mean),
            output_mean: history(&live.output_mean),
            band_reduction: std::array::from_fn(|band| if bands > 0 && band <= bands { reductions[band] } else { 0.0 }),
        }
    }
}

impl CompController {
    /// What a panel reads while it's open.
    #[must_use]
    pub fn reader(&self) -> Reader {
        let held = self.held.clone();
        Reader {
            meters: self.meters(),
            values: Box::new(move || held.lock().0),
            rate: *self.rate.lock(),
        }
    }
}
