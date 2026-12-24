//! SwiftF0: a small convolutional pitch tracker, run in plain Rust.
//!
//! The network and its weights are Lars Nieradzik's SwiftF0
//! (<https://github.com/lars76/swift-f0>, commit `9495fd31`), both under MIT
//! (`LICENSE` beside this file). Its author notes that part of the training
//! data doesn't allow commercial use, and that MIT covers only his own work.
//! `weights.bin` is that model's constants as little-endian `f32`s, in the
//! order [`SwiftF0::new`] reads them.
//!
//! It hears mono audio at 16 kHz and answers a pitch and a confidence every
//! 256 samples (16 ms), between 46.9 Hz and 2093.8 Hz. A frame is voiced at a
//! confidence of 0.5 or more. It looks 176 ms ahead, so it's for takes, not
//! for live input.
//!
//! There's no runtime to load, so it runs wherever Rust does (the web and
//! iOS too).

mod network;

use self::network::Network;
use crate::resample::resample;

/// The rate the network hears.
pub const RATE: f64 = 16_000.0;
/// Samples (at [`RATE`]) from one frame to the next.
pub const HOP: usize = 256;
/// Seconds from one frame to the next.
pub const FRAME_SECONDS: f64 = HOP as f64 / RATE;
/// A frame at this confidence or more is voiced.
pub const VOICED: f32 = 0.5;

/// What the frames see either side of them, in frames: a long take is run in
/// windows that overlap by this much, and comes out as if run whole.
const BEFORE: usize = 11;
const AFTER: usize = 10;
/// Short enough that a window's rows stay in the processor's cache.
const WINDOW: usize = 235;
/// A hop whose loudest sample is under this (-60 dB) is silence.
const SILENCE: f32 = 1e-3;

/// One frame of the pitch track; frame `n` is centred on `n` × 16 ms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct F0Frame {
    pub hz: f32,
    pub confidence: f32,
}

impl F0Frame {
    /// The pitch, when the frame is voiced.
    pub fn voiced(&self) -> Option<f32> {
        (self.confidence >= VOICED).then_some(self.hz)
    }
}

/// The tracker, its weights read once.
pub struct SwiftF0 {
    network: Network,
}

impl Default for SwiftF0 {
    fn default() -> Self {
        Self::new()
    }
}

impl SwiftF0 {
    pub fn new() -> Self {
        Self { network: Network::new() }
    }

    /// The pitch track of `samples` at `rate`. A quiet take is brought up to
    /// a level the network knows first (it doesn't normalise for itself).
    pub fn track(&self, samples: &[f32], rate: f64) -> Vec<F0Frame> {
        let mut audio = resample(samples, rate, RATE);
        let peak = audio.iter().fold(0.0f32, |peak, x| peak.max(x.abs()));
        if peak > 0.0 && peak < 0.25 {
            let gain = 0.5 / peak;
            audio.iter_mut().for_each(|x| *x *= gain);
        }
        self.track_16k(&audio)
    }

    /// [`track`](Self::track) for audio already at [`RATE`], its level left
    /// alone.
    pub fn track_16k(&self, audio: &[f32]) -> Vec<F0Frame> {
        if audio.is_empty() {
            return Vec::new();
        }
        let count = (audio.len() / HOP).max(1);
        let window = |start: usize| -> Vec<F0Frame> {
            let end = (start + WINDOW).min(count);
            let left = start.saturating_sub(BEFORE);
            let until = if end < count {
                ((end + AFTER) * HOP).min(audio.len())
            } else {
                audio.len()
            };
            self.network
                .run(&audio[left * HOP..until])
                .into_iter()
                .skip(start - left)
                .take(end - start)
                .collect()
        };
        let starts: Vec<usize> = (0..count).step_by(WINDOW).collect();
        let mut frames = in_order(&starts, window);
        for (frame, hop) in frames.iter_mut().zip(audio.chunks(HOP)) {
            if hop.iter().all(|x| x.abs() < SILENCE) {
                frame.confidence = 0.0;
            }
        }
        frames
    }
}

/// `work` on each of `starts`, on as many threads as help, the answers
/// joined in order.
#[cfg(not(target_family = "wasm"))]
fn in_order(starts: &[usize], work: impl Fn(usize) -> Vec<F0Frame> + Sync) -> Vec<F0Frame> {
    /// Leave the rest of the machine to whoever is playing.
    const MOST: usize = 4;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() / 2).clamp(1, MOST);
    let share = starts.len().div_ceil(threads).max(1);
    let work = &work;
    std::thread::scope(|scope| {
        let parts: Vec<_> = starts
            .chunks(share)
            .map(|part| scope.spawn(move || part.iter().flat_map(|start| work(*start)).collect::<Vec<_>>()))
            .collect();
        parts
            .into_iter()
            .flat_map(|part| part.join().expect("the network doesn't panic"))
            .collect()
    })
}

#[cfg(target_family = "wasm")]
fn in_order(starts: &[usize], work: impl Fn(usize) -> Vec<F0Frame>) -> Vec<F0Frame> {
    starts.iter().flat_map(|start| work(*start)).collect()
}
