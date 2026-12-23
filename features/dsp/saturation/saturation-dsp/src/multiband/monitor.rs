//! The panel requests one stereo window at a time. The audio thread owns
//! the samples while filling, the panel while reading. No FFT on playback.
use std::collections::BTreeMap;
use std::sync::{
    Arc, LazyLock, Mutex, Weak,
    atomic::{
        AtomicU32,
        Ordering::{Acquire, Relaxed, Release},
    },
};

use realfft::{RealFftPlanner, RealToComplex};
use saturation::{MAX_BANDS, MAX_MOD_SOURCES};

const N: usize = 2048;
/// Samples one spectrum is measured over.
pub const WINDOW: usize = N;
const IDLE: u32 = 0;
const REQUEST: u32 = 1;
const READY: u32 = 2;
const READING: u32 = 3;
pub const BINS: usize = 96;
pub type Spectrum = [[f32; BINS]; MAX_BANDS];

// Only slot construction and editor attachment touch this directory. Offline
// renderers never register, even when exporting the open project.
// layout:allow(static) Weak slot handles connect the local editor to its processor outside the audio callback.
static SLOTS: LazyLock<Mutex<BTreeMap<String, Weak<Window>>>> = LazyLock::new(Default::default);

struct Window {
    samples: Vec<AtomicU32>,
    rate: f64,
    state: AtomicU32,
    controller: AtomicU32,
    levels: [AtomicU32; MAX_MOD_SOURCES],
}

pub(super) struct Writer {
    data: Arc<Window>,
    cursor: usize,
}

impl Writer {
    pub(super) fn register(slot: &str, rate: f64) -> Self {
        let data = Arc::new(Window {
            samples: (0..N * 2 * MAX_BANDS).map(|_| AtomicU32::new(0)).collect(),
            rate,
            state: AtomicU32::new(IDLE),
            controller: AtomicU32::new(0),
            levels: Default::default(),
        });
        let mut slots = SLOTS.lock().unwrap_or_else(|e| e.into_inner());
        slots.retain(|_, v| v.strong_count() != 0);
        slots.insert(slot.to_owned(), Arc::downgrade(&data));
        Self { data, cursor: 0 }
    }

    pub(super) fn midi(&self, number: u8) {
        let sequence = self.data.controller.load(Relaxed).wrapping_add(256);
        self.data.controller.store((sequence & !255) | u32::from(number), Release);
    }

    #[inline]
    pub(super) fn frame(&mut self, bands: &[[f64; 2]; MAX_BANDS], sources: &[f64; MAX_MOD_SOURCES]) {
        if self.data.state.load(Acquire) != REQUEST {
            return;
        }
        for (i, pair) in bands.iter().enumerate() {
            for (ch, x) in pair.iter().enumerate() {
                self.data.samples[(2 * i + ch) * N + self.cursor].store((*x as f32).to_bits(), Relaxed);
            }
        }
        self.cursor += 1;
        if self.cursor == N {
            for (level, value) in self.data.levels.iter().zip(sources) {
                level.store((*value as f32).to_bits(), Relaxed);
            }
            self.cursor = 0;
            self.data.state.store(READY, Release);
        }
    }
}

pub struct Analyzer {
    plan: Arc<dyn RealToComplex<f32>>,
    input: Vec<f32>,
    pub levels: [f32; MAX_MOD_SOURCES],
    window: Vec<f32>,
    out: Vec<realfft::num_complex::Complex32>,
    scratch: Vec<realfft::num_complex::Complex32>,
}
impl Default for Analyzer {
    fn default() -> Self {
        let plan = RealFftPlanner::new().plan_fft_forward(N);
        Self {
            out: plan.make_output_vec(),
            scratch: plan.make_scratch_vec(),
            plan,
            input: vec![0.; N],
            levels: [0.; MAX_MOD_SOURCES],
            window: (0..N)
                .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos())
                .collect(),
        }
    }
}

impl Analyzer {
    /// `points` levels, dB, 20 Hz to 20 kHz evenly in octaves, of the last
    /// samples in `window` (at most [`WINDOW`]; what's missing is silence).
    pub fn levels(&mut self, window: &[f32], rate: f64, points: usize) -> Vec<f32> {
        let from = window.len().saturating_sub(N);
        self.input.fill(0.);
        for ((x, sample), w) in self.input.iter_mut().zip(&window[from..]).zip(&self.window) {
            *x = sample * w;
        }
        self.plan
            .process_with_scratch(&mut self.input, &mut self.out, &mut self.scratch)
            .expect("FFT dimensions");
        let hz: Vec<f32> = (0..self.out.len()).map(|k| (k as f64 * rate / N as f64) as f32).collect();
        let db: Vec<f32> = self
            .out
            .iter()
            .map(|y| 20. * (y.norm() * 4. / N as f32).max(1e-6).log10())
            .collect();
        dsp_core::audio::spectrum::spread(&hz, &db, points)
    }

    /// Read on the UI tick. The sequence distinguishes consecutive messages
    /// from the same physical knob.
    pub fn poll(&mut self, slot: &str, count: usize) -> Option<(u32, Option<Spectrum>)> {
        let data = SLOTS.lock().unwrap_or_else(|e| e.into_inner()).get(slot)?.upgrade()?;
        let cc = data.controller.load(Acquire);
        let state = data.state.load(Acquire);
        if state == REQUEST {
            return Some((cc, None));
        }
        let mut bands = [[-100.; BINS]; MAX_BANDS];
        if state == READY && data.state.compare_exchange(READY, READING, Acquire, Relaxed).is_ok() {
            self.levels = core::array::from_fn(|i| f32::from_bits(data.levels[i].load(Relaxed)));
            for (i, band) in bands.iter_mut().enumerate().take(count) {
                for ch in 0..2 {
                    let start = (i * 2 + ch) * N;
                    for ((x, a), w) in self.input.iter_mut().zip(&data.samples[start..]).zip(&self.window) {
                        *x = f32::from_bits(a.load(Relaxed)) * w;
                    }
                    self.plan
                        .process_with_scratch(&mut self.input, &mut self.out, &mut self.scratch)
                        .expect("FFT dimensions");
                    for (k, y) in self.out.iter().enumerate().skip(1) {
                        let hz = k as f64 * data.rate / N as f64;
                        if !(20.0..20000.).contains(&hz) {
                            continue;
                        }
                        let j = ((hz / 20.).log10() / 3. * BINS as f64) as usize;
                        let db = 20. * (y.norm() * 4. / N as f32).max(1e-5).log10();
                        let bin = &mut band[j.min(BINS - 1)];
                        *bin = db.max(*bin);
                    }
                }
            }
            data.state.store(REQUEST, Release);
            return Some((cc, Some(bands)));
        }
        if state == IDLE {
            data.state.store(REQUEST, Release);
        }
        Some((cc, None))
    }
}
