//! What a panel draws of the saturator while it plays: the spectra in, out
//! and of each band, each band's levels, drive and dynamics, and where every
//! modulation source, slot and pad stands. The audio thread writes it only
//! while somebody reads. Without bands only the spectra in and out move, and
//! the circuit's own curve.

use super::shape::{Law, Shape, Shapes};
use super::{SaturationController, Values};
use dsp_core::audio::spectrum::{self, Levels, Ring};
use dsp_core::audio::watched::Watched;
use saturation::multiband::{MB_BAND_PARAMETERS, MB_GLOBAL_PARAMETERS};
use saturation::{LEGACY_PARAMETER_COUNT, PARAMETER_COUNT};
use saturation::{MAX_BANDS, MAX_MOD_SLOTS, MAX_MOD_SOURCES, multiband::PADS};
use saturation_dsp::multiband::MultibandProcessor;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// Points across the whole's spectra, 20 Hz to 20 kHz evenly in octaves (as
/// the EQ's), and across a band's.
pub const SPECTRUM_BINS: usize = 480;
pub const BAND_BINS: usize = 128;
/// How long one look keeps the audio thread measuring.
const LOOK_SECONDS: f64 = 0.7;
const SILENT_DB: f32 = spectrum::SILENT_DB;
const AXES: usize = 2 * PADS;
/// How long the furthest the sound reached takes to fall to a third, s.
const REACH_SECONDS: f64 = 0.15;
/// The circuit's profile, then its knobs in `Controls`' order.
const KNOBS: [usize; 8] = [
    super::PROFILE,
    super::DRIVE,
    super::BIAS,
    super::SAG,
    super::TILT,
    super::CHARACTER_A,
    super::CHARACTER_B,
    super::MIX,
];

/// Where band `at`'s style is in [`Values`].
const fn style_place(at: usize) -> usize {
    LEGACY_PARAMETER_COUNT + MB_GLOBAL_PARAMETERS + at * MB_BAND_PARAMETERS
}
const _: () = assert!(style_place(MAX_BANDS) <= PARAMETER_COUNT);

fn store(to: &AtomicU32, value: f64) {
    to.store((value as f32).to_bits(), Ordering::Relaxed);
}

fn load(from: &AtomicU32) -> f32 {
    f32::from_bits(from.load(Ordering::Relaxed))
}

/// No louder than 200 dB, however broken a sample was.
fn decibels(linear: f32) -> f32 {
    (20.0 * linear.clamp(1e-6, 1e10).log10()).max(SILENT_DB)
}

/// One band's numbers: levels linear, the rest as [`Readings`] says them.
struct Band {
    sound: Ring,
    input: AtomicU32,
    output: AtomicU32,
    drive: AtomicU32,
    dynamics: AtomicU32,
    /// The furthest its input reached, linear, falling back.
    reach: AtomicU32,
    style: AtomicU32,
}

/// Shared between the audio thread and a reader.
pub(crate) struct Live {
    watched: Watched,
    /// Whether what's here has been kept up since somebody began to look.
    /// If not it's from the last time, and no reader is told it.
    current: AtomicBool,
    /// Whether the last block went through the bands: without them nothing
    /// below `bands` moves.
    banded: AtomicBool,
    input: Ring,
    output: Ring,
    /// As a band's.
    reach: AtomicU32,
    /// [`KNOBS`] as they play.
    knobs: [AtomicU32; KNOBS.len()],
    /// The bands playing.
    count: AtomicU32,
    rate: f64,
    bands: [Band; MAX_BANDS],
    sources: [AtomicU32; MAX_MOD_SOURCES],
    phases: [AtomicU32; MAX_MOD_SOURCES],
    heard: [AtomicU32; MAX_MOD_SOURCES],
    slots: [AtomicU32; MAX_MOD_SLOTS],
    axes: [AtomicU32; AXES],
}

fn middle<'a>(left: &'a [f32], right: &'a [f32]) -> impl Iterator<Item = f32> + 'a {
    left.iter().zip(right).map(|(l, r)| f32::midpoint(*l, *r))
}

impl Live {
    pub fn new(rate: f64) -> Self {
        let ring = || Ring::new(spectrum::window(rate));
        Self {
            watched: Watched::default(),
            current: AtomicBool::new(false),
            banded: AtomicBool::new(false),
            input: ring(),
            output: ring(),
            reach: AtomicU32::default(),
            knobs: Default::default(),
            count: AtomicU32::default(),
            rate: rate.max(1.0),
            bands: std::array::from_fn(|_| Band {
                sound: ring(),
                input: AtomicU32::default(),
                output: AtomicU32::default(),
                drive: AtomicU32::default(),
                dynamics: AtomicU32::default(),
                reach: AtomicU32::default(),
                style: AtomicU32::default(),
            }),
            sources: Default::default(),
            phases: Default::default(),
            heard: Default::default(),
            slots: std::array::from_fn(|_| AtomicU32::new(0)),
            axes: Default::default(),
        }
    }

    pub fn is_watched(&self) -> bool {
        self.watched.is_watched()
    }

    /// Nobody looks.
    pub fn rest(&self) {
        self.current.store(false, Ordering::Relaxed);
    }

    /// What's about to be played.
    pub fn enter(&self, left: &[f32], right: &[f32]) {
        if !self.current.load(Ordering::Relaxed) {
            self.input.silence();
            self.output.silence();
            store(&self.reach, 0.0);
            self.banded.store(false, Ordering::Relaxed);
        }
        self.input.keep(middle(left, right));
        let loudest = left.iter().chain(right).fold(0.0_f32, |far, x| far.max(x.abs()));
        self.reached(&self.reach, loudest, left.len());
    }

    /// The furthest reached: `loudest` now, or what is left of it.
    fn reached(&self, reach: &AtomicU32, loudest: f32, frames: usize) {
        let kept = (1.0 - frames as f64 / (REACH_SECONDS * self.rate)).max(0.0);
        store(reach, f64::from(loudest).max(f64::from(load(reach)) * kept));
    }

    /// What left, played with `values`, and where the bands stand (`None`
    /// without them).
    pub fn leave(&self, left: &[f32], right: &[f32], values: &Values, playing: Option<&MultibandProcessor>) {
        self.output.keep(middle(left, right));
        for (knob, at) in self.knobs.iter().zip(KNOBS) {
            store(knob, values.0[at]);
        }
        if let Some(playing) = playing {
            self.leave_bands(playing, values, left.len());
        }
        self.banded.store(playing.is_some(), Ordering::Relaxed);
        self.current.store(true, Ordering::Release);
        self.watched.played(left.len() as u32);
    }

    fn leave_bands(&self, playing: &MultibandProcessor, values: &Values, frames: usize) {
        let began = !self.banded.load(Ordering::Relaxed);
        let meters = playing.meters();
        for (at, (band, meter)) in self.bands.iter().zip(&meters.bands).enumerate() {
            if began {
                band.sound.silence();
                store(&band.reach, 0.0);
            }
            // One past the last band is silent, whatever it played before.
            let kept = playing.kept(at).iter().copied();
            band.sound.keep(kept.chain(std::iter::repeat(0.0)).take(frames));
            store(&band.input, f64::from(meter.input_peak));
            store(&band.output, f64::from(meter.output_peak));
            store(&band.drive, f64::from(meter.effective_drive));
            store(&band.dynamics, playing.band_dynamics_db(at));
            store(&band.style, values.0[style_place(at)]);
            self.reached(&band.reach, meter.input_peak, frames);
        }
        store(&self.count, meters.band_count as f64);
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
    /// [`SPECTRUM_BINS`] levels each, dB: after the saturator and before it;
    /// and [`BAND_BINS`] of each band as it leaves its shaper.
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
    /// How the circuit bends the sound (straight while the bands play), and
    /// how each band does.
    pub shape: Shape,
    pub band_shapes: [Shape; MAX_BANDS],
}

impl Readings {
    /// Before anything is measured.
    fn nothing() -> Self {
        let silent = |points| vec![SILENT_DB; points];
        Self {
            output: silent(SPECTRUM_BINS),
            input: silent(SPECTRUM_BINS),
            bands: vec![silent(BAND_BINS); MAX_BANDS],
            band_input: [SILENT_DB; MAX_BANDS],
            band_output: [SILENT_DB; MAX_BANDS],
            band_drive: [0.0; MAX_BANDS],
            band_dynamics: [0.0; MAX_BANDS],
            sources: [0.0; MAX_MOD_SOURCES],
            phases: [0.0; MAX_MOD_SOURCES],
            heard: [SILENT_DB; MAX_MOD_SOURCES],
            slots: [0.0; MAX_MOD_SLOTS],
            axes: [0.0; AXES],
            shape: Shape::straight(),
            band_shapes: [Shape::straight(); MAX_BANDS],
        }
    }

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
        let mut shape = |name: &str, shape: &Shape| {
            feeds.push((format!("transfer{name}"), wide(&shape.transfer)));
            feeds.push((format!("reach{name}"), wide(&shape.reach)));
            feeds.push((format!("harmonics{name}"), wide(&shape.harmonics)));
        };
        shape("", &self.shape);
        for (at, band) in self.band_shapes.iter().enumerate() {
            shape(&format!("_band_{}", at + 1), band);
        }
        feeds
    }
}

/// Reads the saturator for a panel, off the audio thread. Each look keeps
/// the audio thread measuring for the next half second or so.
pub struct Reader {
    live: Arc<Live>,
    rate: f64,
    levels: Levels,
    shapes: Mutex<Shapes>,
}

impl Reader {
    /// The saturator now. The first look after a while finds nothing: it
    /// only starts the measuring.
    #[must_use]
    pub fn read(&self) -> Readings {
        let live = &self.live;
        live.watched.look((LOOK_SECONDS * self.rate) as u32);
        if !live.current.load(Ordering::Acquire) {
            return Readings::nothing();
        }
        let spectrum = |ring: &Ring, points| self.levels.of(ring, points);
        let mut shapes = self.shapes.lock().unwrap_or_else(PoisonError::into_inner);
        let whole = Readings {
            output: spectrum(&live.output, SPECTRUM_BINS),
            input: spectrum(&live.input, SPECTRUM_BINS),
            ..Readings::nothing()
        };
        if !live.banded.load(Ordering::Relaxed) {
            let [profile, knobs @ ..] = live.knobs.each_ref().map(load);
            let law = Law::Circuit(profile.round().max(0.0) as usize, knobs);
            return Readings {
                shape: shapes.shape(0, law, load(&live.reach)),
                ..whole
            };
        }
        let count = load(&live.count) as usize;
        let mut band_shapes = whole.band_shapes;
        for (at, (shape, band)) in band_shapes.iter_mut().zip(&live.bands).take(count).enumerate() {
            let law = Law::Band(load(&band.style).round().max(0.0) as usize, load(&band.drive));
            *shape = shapes.shape(1 + at, law, load(&band.reach));
        }
        let band = |of: fn(&Band) -> &AtomicU32| std::array::from_fn(|at| load(of(&live.bands[at])));
        Readings {
            bands: live.bands.iter().map(|band| spectrum(&band.sound, BAND_BINS)).collect(),
            band_input: band(|b| &b.input).map(decibels),
            band_output: band(|b| &b.output).map(decibels),
            band_drive: band(|b| &b.drive),
            band_dynamics: band(|b| &b.dynamics),
            sources: live.sources.each_ref().map(load),
            phases: live.phases.each_ref().map(load),
            heard: live.heard.each_ref().map(load).map(decibels),
            slots: live.slots.each_ref().map(load),
            axes: live.axes.each_ref().map(load),
            band_shapes,
            ..whole
        }
    }
}

impl SaturationController {
    /// What a panel reads while it's open.
    #[must_use]
    pub fn reader(&self) -> Reader {
        let rate = self.spec.lock().sample_rate;
        Reader {
            live: Arc::clone(&self.control_live.lock()),
            rate,
            levels: Levels::new(rate),
            shapes: Mutex::new(Shapes::new()),
        }
    }
}
