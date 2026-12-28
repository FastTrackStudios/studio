//! A clip played through the phase vocoder (`stretch_dsp::pv::Stretcher`):
//! a rate that keeps its pitch, a pitch shift that keeps its time, or both.
//!
//! The vocoder pulls its input from the clip's media at any position, so
//! it needs no input buffering and adds no latency: output frame 0 after a
//! seek *is* the input frame sought (its own notes). The clip's warp says
//! which content frame each item frame plays; the vocoder runs in a
//! coordinate that rises as the item plays (the content frame, or for a
//! reversed item the distance back from its first played frame), at the
//! warp's speed. With no stretch markers the speed is the item's rate
//! throughout, given as is; with markers it changes, and each chunk is run
//! at the speed that lands it where the warp says the chunk ends.
//!
//! Built on the control side (the vocoder allocates there, once); played on
//! the real-time side through a lock taken without waiting, that nothing
//! else takes. A jump (a seek, the item moved, the first block) seeks it
//! again from where the warp says; consecutive blocks carry on.

use std::sync::{Mutex, PoisonError};

use stretch_dsp::pv::{Config, Source, Stretcher};

use crate::warp::Warp;

/// Frames rendered at a time: the stack buffers' size.
const CHUNK: usize = 256;

/// A moving warp or pitch envelope is sampled on the voice's own clock.
/// Carry a partial interval across callbacks, including a change between
/// the live and render-ahead block sizes.
const CONTROL_FRAMES: usize = 64;

/// The slowest and fastest the vocoder is run, input frames per output.
const SPEEDS: (f64, f64) = (1e-3, 64.0);

/// Where a voice's vocoder reads: a frame of its coordinate as `(left,
/// right)`, zero where there's nothing.
pub trait Frames {
    /// The frames `from..until` are about to be read (a window fetches
    /// them here).
    fn prepare(&mut self, _from: i64, _until: i64) {}
    fn frame(&mut self, at: i64) -> (f32, f32);
    /// Whether what it plays keeps in phase with a guide, whose frames are
    /// then read as the frames are: `prepare_guide` first.
    fn guided(&self) -> bool {
        false
    }
    /// The guide's frames `from..until` are about to be read: whether they
    /// can be.
    fn prepare_guide(&mut self, _from: i64, _until: i64) -> bool {
        false
    }
    /// The guide's frame heard with content frame `at`, mono.
    fn guide_frame(&mut self, _at: i64) -> f32 {
        0.0
    }
}

struct Pull<'a, F: Frames> {
    frames: &'a mut F,
    base: f64,
    direction: f64,
}

impl<F: Frames> Source for Pull<'_, F> {
    fn read(&mut self, start: i64, left: &mut [f32], right: &mut [f32]) {
        let end = start + left.len() as i64;
        let (a, b) = (
            self.base + self.direction * start as f64,
            self.base + self.direction * (end - 1) as f64,
        );
        self.frames.prepare(a.min(b).round() as i64, a.max(b).round() as i64 + 1);
        for (j, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let x = start + j as i64;
            let content = (self.base + self.direction * x as f64).round() as i64;
            (*l, *r) = self.frames.frame(content);
        }
    }

    fn guide(&mut self, start: i64, guide: &mut [f32]) -> bool {
        if !self.frames.guided() {
            return false;
        }
        let end = start + guide.len() as i64;
        let (a, b) = (
            self.base + self.direction * start as f64,
            self.base + self.direction * (end - 1) as f64,
        );
        // Not read yet: by its own phases, rather than by silence's.
        if !self.frames.prepare_guide(a.min(b).round() as i64, a.max(b).round() as i64 + 1) {
            return false;
        }
        for (j, g) in guide.iter_mut().enumerate() {
            let content = (self.base + self.direction * (start + j as i64) as f64).round() as i64;
            *g = self.frames.guide_frame(content);
        }
        true
    }
}

struct State {
    stretcher: Stretcher,
    /// The item frame the next block should start on, to carry on.
    next: Option<i64>,
    speed: f64,
    transpose: f32,
    remaining: usize,
    /// The vocoder coordinate at the end of the current interval.
    position: f64,
}

/// One clip's vocoder and how it plays.
pub struct Voice {
    pub warp: Warp,
    /// The pitch shift, semitones.
    pub semitones: f64,
    /// Whether the pitch follows the speed too (a rate without preserved
    /// pitch, under a pitch shift).
    pub with_rate: bool,
    /// A pitch envelope, semitones added to [`Voice::semitones`], and
    /// where item frame 0 is in it, seconds.
    pub pitch_curve: Vec<curve::Point>,
    pub curve_shift: f64,
    per_frame: f64,
    /// The coordinate's content frame 0, and which way it runs.
    base: f64,
    direction: f64,
    /// Content frames it reads before the one it plays.
    reach_back: i64,
    state: Mutex<State>,
}

impl std::fmt::Debug for Voice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Voice")
            .field("warp", &self.warp)
            .field("semitones", &self.semitones)
            .field("with_rate", &self.with_rate)
            .finish_non_exhaustive()
    }
}

impl Voice {
    /// A voice for `warp`, at `frames_per_second`. On the control side:
    /// the vocoder allocates here.
    pub fn new(warp: Warp, semitones: f64, with_rate: bool, frames_per_second: f64) -> Voice {
        let (base, direction) = match warp.reversed {
            Some(_) => (warp.at(0.0).round(), -1.0),
            None => (0.0, 1.0),
        };
        let voice = Voice {
            warp,
            semitones,
            with_rate,
            pitch_curve: Vec::new(),
            curve_shift: 0.0,
            per_frame: 1.0 / frames_per_second,
            base,
            direction,
            reach_back: Config::for_sample_rate(frames_per_second).reach_back() as i64,
            state: Mutex::new(State {
                stretcher: Stretcher::new(Config::for_sample_rate(frames_per_second)),
                next: None,
                position: 0.0,
                speed: 1.0,
                transpose: 1.0,
                remaining: 0,
            }),
        };
        // Locked once here: on macOS the first lock of a std mutex
        // allocates (as `plugin_instance::PluginCell::new` notes).
        drop(voice.state.lock().unwrap_or_else(PoisonError::into_inner));
        voice
    }

    /// The same voice, its pitch moved by `curve` (semitones), item frame 0
    /// being `shift` seconds into it.
    pub fn with_pitch_curve(mut self, curve: Vec<curve::Point>, shift: f64) -> Voice {
        (self.pitch_curve, self.curve_shift) = (curve, shift);
        self
    }

    /// Whether it plays what a voice for these would.
    pub fn plays(&self, warp: &Warp, semitones: f64, with_rate: bool) -> bool {
        self.warp == *warp && self.semitones == semitones && self.with_rate == with_rate
    }

    /// The first content frame it reads to start at item frame `k`: before
    /// the one it plays, for the vocoder hears what leads up to it. A
    /// reversed one, whose window has nothing above its first frame, reads
    /// from the frame it plays.
    pub fn reads_from(&self, k: f64) -> i64 {
        let at = self.warp.at(k).floor() as i64;
        if self.warp.reversed.is_some() {
            at
        } else {
            at.saturating_sub(self.reach_back).max(0)
        }
    }

    /// The coordinate item frame `k` plays.
    fn coordinate(&self, k: i64) -> f64 {
        self.direction * (self.warp.at(k as f64) - self.base)
    }

    /// Input frames per output frame from item frame `k` over `n` frames,
    /// from `position`.
    fn speed(&self, position: f64, k: i64, n: usize) -> f64 {
        let speed = if self.warp.pins.is_empty() {
            self.warp.rate
        } else {
            (self.coordinate(k + n as i64) - position) / n as f64
        };
        speed.clamp(SPEEDS.0, SPEEDS.1)
    }

    fn transpose(&self, speed: f64, k: i64) -> f32 {
        let moved = curve::value_at(&self.pitch_curve, self.curve_shift + k as f64 * self.per_frame).unwrap_or(0.0);
        let shift = ((self.semitones + moved) / 12.0).exp2();
        (if self.with_rate { shift * speed } else { shift }) as f32
    }

    /// A retained clip is starting a new run, even if playback happens
    /// to land exactly where the previous run left off. Only the audio
    /// thread touches the voice, and only once the clip actually plays.
    pub(super) fn restart(&self) {
        if let Ok(mut state) = self.state.try_lock() {
            state.next = None;
        }
    }

    /// Item frames `from..until` of the clip, through `level` (its gain and
    /// fade at an item frame), added into `add` at each item frame. Real-
    /// time safe; plays nothing if the voice is busy (never: only the
    /// player takes it).
    pub fn play(&self, (from, until): (i64, i64), frames: &mut impl Frames, mut add: impl FnMut(i64, f32, f32)) {
        let Ok(mut state) = self.state.try_lock() else { return };
        let state = &mut *state;
        let mut pull = Pull {
            frames,
            base: self.base,
            direction: self.direction,
        };
        let interval = if self.warp.pins.is_empty() && self.pitch_curve.is_empty() {
            CHUNK
        } else {
            CONTROL_FRAMES
        };
        let mut seek = state.next != Some(from);
        if seek {
            state.position = self.coordinate(from);
            state.remaining = 0;
        }
        let (mut left, mut right) = ([0.0f32; CHUNK], [0.0f32; CHUNK]);
        let mut k = from;
        while k < until {
            if state.remaining == 0 {
                state.speed = self.speed(state.position, k, interval);
                state.transpose = self.transpose(state.speed, k);
                if seek {
                    state.stretcher.seek(state.position, state.speed, state.transpose, &mut pull);
                    seek = false;
                }
                state.position += state.speed * interval as f64;
                state.remaining = interval;
            }
            let n = ((until - k) as usize).min(state.remaining);
            state
                .stretcher
                .render(&mut left[..n], &mut right[..n], state.speed, state.transpose, &mut pull);
            state.remaining -= n;
            for j in 0..n {
                add(k + j as i64, left[j], right[j]);
            }
            k += n as i64;
        }
        state.next = Some(until);
    }
}
