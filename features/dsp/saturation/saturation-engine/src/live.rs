//! What a panel draws of the saturator while it plays: the spectra in, out
//! and of each band, each band's levels, drive and dynamics, and where every
//! modulation source, slot and pad stands. The audio thread writes it only
//! while somebody reads. Without bands only the spectra in and out move.

use super::SaturationController;
use dsp_core::audio::watched::Watched;
use saturation::{MAX_BANDS, MAX_MOD_SLOTS, MAX_MOD_SOURCES, multiband::PADS};
use saturation_dsp::multiband::{MultibandProcessor, monitor};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// Points across a spectrum, 20 Hz to 20 kHz evenly in octaves.
pub const SPECTRUM_BINS: usize = 128;
/// Frames one look keeps the audio thread measuring for.
const LOOK_FRAMES: u32 = 32_768;
const SILENT_DB: f32 = -120.0;
const AXES: usize = 2 * PADS;

/// The last samples of one signal.
struct Ring {
    kept: Box<[AtomicU32]>,
    next: AtomicUsize,
}

impl Default for Ring {
    fn default() -> Self {
        Self {
            kept: (0..monitor::WINDOW).map(|_| AtomicU32::new(0)).collect(),
            next: AtomicUsize::new(0),
        }
    }
}

impl Ring {
    fn keep(&self, samples: impl Iterator<Item = f32>) {
        let mut at = self.next.load(Ordering::Relaxed);
        for sample in samples {
            self.kept[at].store(sample.to_bits(), Ordering::Relaxed);
            at = (at + 1) % self.kept.len();
        }
        self.next.store(at, Ordering::Release);
    }

    fn read(&self) -> Vec<f32> {
        let from = self.next.load(Ordering::Acquire);
        let (new, old) = (&self.kept[..from], &self.kept[from..]);
        old.iter().chain(new).map(load).collect()
    }
}

fn store(to: &AtomicU32, value: f64) {
    to.store((value as f32).to_bits(), Ordering::Relaxed);
}

fn load(from: &AtomicU32) -> f32 {
    f32::from_bits(from.load(Ordering::Relaxed))
}

fn decibels(linear: f32) -> f32 {
    (20.0 * linear.max(1e-6).log10()).max(SILENT_DB)
}

/// One band's numbers: levels linear, the rest as [`Readings`] says them.
#[derive(Default)]
struct Band {
    sound: Ring,
    input: AtomicU32,
    output: AtomicU32,
    drive: AtomicU32,
    dynamics: AtomicU32,
}

/// Shared between the audio thread and a reader.
pub(crate) struct Live {
    watched: Watched,
    input: Ring,
    output: Ring,
    bands: [Band; MAX_BANDS],
    sources: [AtomicU32; MAX_MOD_SOURCES],
    phases: [AtomicU32; MAX_MOD_SOURCES],
    heard: [AtomicU32; MAX_MOD_SOURCES],
    slots: [AtomicU32; MAX_MOD_SLOTS],
    axes: [AtomicU32; AXES],
}

impl Default for Live {
    fn default() -> Self {
        Self {
            watched: Watched::default(),
            input: Ring::default(),
            output: Ring::default(),
            bands: Default::default(),
            sources: Default::default(),
            phases: Default::default(),
            heard: Default::default(),
            slots: std::array::from_fn(|_| AtomicU32::new(0)),
            axes: Default::default(),
        }
    }
}

fn middle<'a>(left: &'a [f32], right: &'a [f32]) -> impl Iterator<Item = f32> + 'a {
    left.iter().zip(right).map(|(l, r)| f32::midpoint(*l, *r))
}

impl Live {
    pub fn is_watched(&self) -> bool {
        self.watched.is_watched()
    }

    /// What's about to be played.
    pub fn enter(&self, left: &[f32], right: &[f32]) {
        self.input.keep(middle(left, right));
    }

    /// What left, and where the bands stand (`None` without them).
    pub fn leave(&self, left: &[f32], right: &[f32], playing: Option<&MultibandProcessor>) {
        self.output.keep(middle(left, right));
        self.watched.played(left.len() as u32);
        let Some(playing) = playing else { return };
        let meters = playing.meters();
        for (at, (band, meter)) in self.bands.iter().zip(&meters.bands).enumerate() {
            band.sound.keep(playing.kept(at).iter().copied());
            store(&band.input, f64::from(meter.input_peak));
            store(&band.output, f64::from(meter.output_peak));
            store(&band.drive, f64::from(meter.effective_drive));
            store(&band.dynamics, playing.band_dynamics_db(at));
        }
        let now = playing.modulation();
        let all = |to: &[AtomicU32], from: &[f64]| {
            for (to, from) in to.iter().zip(from) {
                store(to, *from);
            }
        };
        all(&self.sources, &now.sources);
        all(&self.phases, &now.phases);
        all(&self.heard, &now.inputs);
        all(&self.slots, &now.slots);
        all(&self.axes, &now.axes);
    }
}

/// One look at the saturator ([`Reader::read`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Readings {
    /// [`SPECTRUM_BINS`] levels each, dB: after the saturator, before it,
    /// and each band as it leaves its shaper.
    pub output: Vec<f32>,
    pub input: Vec<f32>,
    pub bands: Vec<Vec<f32>>,
    /// Each band's peak in and out, dB.
    pub band_input: [f32; MAX_BANDS],
    pub band_output: [f32; MAX_BANDS],
    /// The drive its dynamics leave it, 0 to 1.
    pub band_drive: [f32; MAX_BANDS],
    /// What its dynamics add to its level, dB.
    pub band_dynamics: [f32; MAX_BANDS],
    /// Each source's value, -1 to 1; how far an LFO is through its cycle;
    /// and what an envelope or a follower hears, dB.
    pub sources: [f32; MAX_MOD_SOURCES],
    pub phases: [f32; MAX_MOD_SOURCES],
    pub heard: [f32; MAX_MOD_SOURCES],
    /// What each slot adds to its target now, a share of the target's reach.
    pub slots: [f32; MAX_MOD_SLOTS],
    /// The pads as they stand, x then y of each, -1 to 1.
    pub axes: [f32; AXES],
}

impl Readings {
    /// These by the names a face's meters bind (`effect-schemas`).
    #[must_use]
    pub fn feeds(&self) -> Vec<(String, Vec<f64>)> {
        let wide = |values: &[f32]| values.iter().copied().map(f64::from).collect::<Vec<_>>();
        let mut feeds = vec![
            ("spectrum".to_string(), wide(&self.output)),
            ("spectrum_input".to_string(), wide(&self.input)),
        ];
        for (band, levels) in self.bands.iter().enumerate() {
            feeds.push((format!("spectrum_band_{}", band + 1), wide(levels)));
        }
        let numbered: [(&str, &[f32]); 8] = [
            ("band_input", &self.band_input),
            ("band_output", &self.band_output),
            ("band_drive", &self.band_drive),
            ("band_dynamics", &self.band_dynamics),
            ("source", &self.sources),
            ("source_phase", &self.phases),
            ("source_input", &self.heard),
            ("slot", &self.slots),
        ];
        for (name, values) in numbered {
            for (at, value) in values.iter().enumerate() {
                feeds.push((format!("{name}_{}", at + 1), vec![f64::from(*value)]));
            }
        }
        for (pad, [x, y]) in self.axes.as_chunks::<2>().0.iter().enumerate() {
            feeds.push((format!("pad_x_{}", pad + 1), vec![f64::from(*x)]));
            feeds.push((format!("pad_y_{}", pad + 1), vec![f64::from(*y)]));
        }
        feeds
    }
}

/// Reads the saturator for a panel, off the audio thread. Each look keeps
/// the audio thread measuring for the next half second or so.
pub struct Reader {
    live: Arc<Live>,
    multiband: Box<dyn Fn() -> bool + Send + Sync>,
    rate: f64,
    analyzer: Mutex<monitor::Analyzer>,
}

impl Reader {
    /// The saturator now.
    #[must_use]
    pub fn read(&self) -> Readings {
        let live = &self.live;
        live.watched.look(LOOK_FRAMES);
        let mut analyzer = self.analyzer.lock().unwrap_or_else(PoisonError::into_inner);
        let mut spectrum = |ring: &Ring| analyzer.levels(&ring.read(), self.rate, SPECTRUM_BINS);
        let on = (self.multiband)();
        let silent = || vec![SILENT_DB; SPECTRUM_BINS];
        let band = |of: fn(&Band) -> &AtomicU32| std::array::from_fn(|at| if on { load(of(&live.bands[at])) } else { 0.0 });
        fn all<const N: usize>(on: bool, from: &[AtomicU32; N]) -> [f32; N] {
            std::array::from_fn(|at| if on { load(&from[at]) } else { 0.0 })
        }
        Readings {
            output: spectrum(&live.output),
            input: spectrum(&live.input),
            bands: live
                .bands
                .iter()
                .map(|band| if on { spectrum(&band.sound) } else { silent() })
                .collect(),
            band_input: band(|b| &b.input).map(decibels),
            band_output: band(|b| &b.output).map(decibels),
            band_drive: band(|b| &b.drive),
            band_dynamics: band(|b| &b.dynamics),
            sources: all(on, &live.sources),
            phases: all(on, &live.phases),
            heard: all(on, &live.heard).map(decibels),
            slots: all(on, &live.slots),
            axes: all(on, &live.axes),
        }
    }
}

impl SaturationController {
    /// What a panel reads while it's open.
    #[must_use]
    pub fn reader(&self) -> Reader {
        let held = self.held.clone();
        Reader {
            live: Arc::clone(&self.control_live.lock()),
            multiband: Box::new(move || held.lock().0.multiband()),
            rate: self.spec.lock().sample_rate,
            analyzer: Mutex::default(),
        }
    }
}
