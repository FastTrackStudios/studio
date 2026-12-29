//! The reverb's spectra for a panel: what goes in, the wet alone (after
//! the post EQ, the width and the ducker, before the mix), and what comes
//! out, in dB over a log frequency axis.
//!
//! The audio thread only copies samples into rings ([`SpectraTap`]), and
//! only while someone looks: each [`Spectra::read`] asks for the next half
//! second, and with nobody reading the tap costs one atomic load a block.
//! The Fourier transforms run in `read`, on the reader's thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use dsp_core::num;
use parking_lot::Mutex;
use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};
use rtrb::{Consumer, Producer, RingBuffer};

/// Points in a spectrum, evenly spaced in log frequency.
pub const BINS: usize = 128;
/// The first and last point's frequency, Hz.
pub const RANGE_HZ: (f64, f64) = (20.0, 20_000.0);
/// What silence reads, dB (0 dB is a full-scale sine).
pub const FLOOR_DB: f32 = -120.0;

const FFT: usize = 8192;
/// Stereo frames a ring holds: a reader up to a third of a second late
/// loses nothing.
const RING_FRAMES: usize = 16_384;
/// How long a point takes to fall 60 dB, s.
const FALL_S: f64 = 1.5;
/// With no samples for this long the sound has stopped (not the reader
/// running faster than the blocks), s.
const STOPPED_S: f64 = 0.2;

/// Point `at`'s frequency, Hz.
#[must_use]
pub fn bin_hz(at: usize) -> f64 {
    let (low, high) = RANGE_HZ;
    low * (high / low).powf(num::count_to_f64(at) / num::count_to_f64(BINS - 1))
}

/// One look at the three spectra, dB, each point at [`bin_hz`].
#[derive(Debug, Clone, PartialEq)]
pub struct SpectraFrame {
    pub input: [f32; BINS],
    pub wet: [f32; BINS],
    pub output: [f32; BINS],
    /// The wet's peak since the last look, left and right, 1 being full
    /// scale.
    pub level: [f32; 2],
}

impl Default for SpectraFrame {
    fn default() -> Self {
        Self {
            input: [FLOOR_DB; BINS],
            wet: [FLOOR_DB; BINS],
            output: [FLOOR_DB; BINS],
            level: [0.0; 2],
        }
    }
}

/// The audio thread's end: three rings of interleaved stereo.
pub struct SpectraTap {
    /// Frames still wanted. A reader raises it, the blocks run it down.
    wanted: Arc<AtomicU32>,
    input: Producer<f32>,
    wet: Producer<f32>,
    output: Producer<f32>,
}

impl SpectraTap {
    /// Whether anyone looks at the next `frames`. Real-time safe.
    pub fn begin(&self, frames: usize) -> bool {
        let wanted = self.wanted.load(Ordering::Relaxed);
        if wanted == 0 {
            return false;
        }
        // A reader raising it in between only asks again at its next read.
        let frames = u32::try_from(frames).unwrap_or(u32::MAX);
        self.wanted.store(wanted.saturating_sub(frames), Ordering::Relaxed);
        true
    }

    /// One frame of each. Real-time safe; a full ring drops it.
    #[inline]
    pub fn push(&mut self, input: (f64, f64), wet: (f64, f64), output: (f64, f64)) {
        for (ring, frame) in [(&mut self.input, input), (&mut self.wet, wet), (&mut self.output, output)] {
            // Both halves or neither, so left and right never swap.
            if ring.slots() >= 2 {
                let _ = ring.push(num::f64_to_f32(frame.0));
                let _ = ring.push(num::f64_to_f32(frame.1));
            }
        }
    }
}

/// The reader's end. Share it with whatever draws.
pub struct Spectra {
    wanted: Arc<AtomicU32>,
    rate: f64,
    state: Mutex<Reading>,
}

struct Reading {
    lanes: [Lane; 3],
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    frame: Vec<f32>,
    bins: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    power: Vec<f32>,
}

/// One signal: its ring, its last [`FFT`] frames, and what it shows.
struct Lane {
    ring: Consumer<f32>,
    held: Vec<f32>,
    stopped_s: f64,
    shown: [f32; BINS],
    /// The peak of what the last look took in, left and right.
    level: [f32; 2],
}

impl Lane {
    fn new(ring: Consumer<f32>) -> Self {
        Self {
            ring,
            held: vec![0.0; FFT * 2],
            stopped_s: 0.0,
            shown: [FLOOR_DB; BINS],
            level: [0.0; 2],
        }
    }

    fn clear(&mut self) {
        while self.ring.pop().is_ok() {}
        self.held.fill(0.0);
        self.shown = [FLOOR_DB; BINS];
        self.level = [0.0; 2];
    }

    /// Take what has arrived; how many samples.
    fn take(&mut self) -> usize {
        let mut taken = 0_usize;
        while let Ok(sample) = self.ring.pop() {
            self.held.push(sample);
            taken = taken.saturating_add(1);
        }
        // Between blocks it holds.
        if taken > 0 {
            let new = self.held.len().saturating_sub(taken);
            let peak = |channel: usize| {
                let samples = self.held.iter().skip(new.saturating_add(channel)).step_by(2);
                samples.fold(0.0_f32, |peak, sample| peak.max(sample.abs()))
            };
            self.level = [peak(0), peak(1)];
        }
        let extra = self.held.len().saturating_sub(FFT * 2);
        self.held.drain(..extra);
        taken
    }
}

/// The spectra of a reverb at `rate`: the reader's end and the audio
/// thread's ([`ReverbChain::set_spectra`](crate::ReverbChain::set_spectra)).
#[must_use]
pub fn spectra(rate: f64) -> (Arc<Spectra>, SpectraTap) {
    let wanted = Arc::new(AtomicU32::new(0));
    let ring = || RingBuffer::<f32>::new(RING_FRAMES * 2);
    let ((input, input_rx), (wet, wet_rx), (output, output_rx)) = (ring(), ring(), ring());
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(FFT);
    let step = std::f64::consts::TAU / num::count_to_f64(FFT);
    // Hann, scaled so a full-scale sine reads 0 dB at its peak.
    let window = (0..FFT)
        .map(|n| num::f64_to_f32((1.0 - (step * num::count_to_f64(n)).cos()) * 2.0 / num::count_to_f64(FFT)))
        .collect();
    let state = Reading {
        lanes: [Lane::new(input_rx), Lane::new(wet_rx), Lane::new(output_rx)],
        window,
        frame: fft.make_input_vec(),
        bins: fft.make_output_vec(),
        scratch: fft.make_scratch_vec(),
        power: vec![0.0; FFT / 2 + 1],
        fft,
    };
    let reader = Spectra {
        wanted: Arc::clone(&wanted),
        rate,
        state: Mutex::new(state),
    };
    (
        Arc::new(reader),
        SpectraTap {
            wanted,
            input,
            wet,
            output,
        },
    )
}

impl Spectra {
    /// The spectra now, `dt_s` seconds after the last read (what a point
    /// falls by), and ask for the next half second. A look after a pause
    /// starts from silence. Never on the audio thread.
    #[must_use]
    pub fn read(&self, dt_s: f64) -> SpectraFrame {
        let looked_away = self.wanted.swap(num::f64_to_u32(self.rate * 0.5), Ordering::Relaxed) == 0;
        let mut guard = self.state.lock();
        let state = &mut *guard;
        if looked_away {
            for lane in &mut state.lanes {
                lane.clear();
            }
        }
        let fall = num::f64_to_f32(dt_s.max(0.0) * 60.0 / FALL_S);
        for lane in &mut state.lanes {
            let taken = lane.take();
            lane.stopped_s = if taken > 0 { 0.0 } else { lane.stopped_s + dt_s.max(0.0) };
            if taken == 0 {
                // Between blocks it holds; after the sound stops it falls.
                if lane.stopped_s > STOPPED_S {
                    lane.held.fill(0.0);
                    lane.level = [0.0; 2];
                    for shown in &mut lane.shown {
                        *shown = (*shown - fall).max(FLOOR_DB);
                    }
                }
                continue;
            }
            state.power.fill(0.0);
            for channel in 0..2 {
                let samples = lane.held.iter().skip(channel).step_by(2);
                for ((into, sample), window) in state.frame.iter_mut().zip(samples).zip(&state.window) {
                    *into = sample * window;
                }
                let done = state
                    .fft
                    .process_with_scratch(&mut state.frame, &mut state.bins, &mut state.scratch);
                debug_assert!(done.is_ok(), "the buffers are the plan's own");
                for (power, bin) in state.power.iter_mut().zip(&state.bins) {
                    *power += bin.norm_sqr() * 0.5;
                }
            }
            for (at, shown) in lane.shown.iter_mut().enumerate() {
                let db = 10.0 * power_at(&state.power, at, self.rate).max(1e-20).log10();
                *shown = db.max(*shown - fall).max(FLOOR_DB);
            }
        }
        let [input, wet, output] = &state.lanes;
        SpectraFrame {
            input: input.shown,
            wet: wet.shown,
            output: output.shown,
            level: wet.level,
        }
    }
}

/// The power at point `at`: the loudest line its span holds or, where the
/// lines are further apart than the points, between the two around it.
fn power_at(power: &[f32], at: usize, rate: f64) -> f32 {
    let half = (RANGE_HZ.1 / RANGE_HZ.0).powf(0.5 / num::count_to_f64(BINS - 1));
    let line = |hz: f64| hz * num::count_to_f64(FFT) / rate;
    let (centre, low, high) = (line(bin_hz(at)), line(bin_hz(at) / half), line(bin_hz(at) * half));
    let first = num::f64_to_index(low.ceil());
    let last = num::f64_to_index(high.floor());
    if last > first {
        return power
            .iter()
            .skip(first)
            .take(last.saturating_sub(first).saturating_add(1))
            .fold(0.0, |loudest, p| loudest.max(*p));
    }
    let below = num::f64_to_index(centre.floor());
    let part = num::f64_to_f32(centre - centre.floor());
    let of = |k: usize| power.get(k).copied().unwrap_or(0.0);
    of(below) + (of(below.saturating_add(1)) - of(below)) * part
}
