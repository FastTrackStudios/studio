//! A whole track's sound played slower or faster, its pitch kept: the
//! transport's play rate with its preserve-pitch switch on.
//!
//! What a correction of a fraction of a percent hides in splices
//! ([`History::play_kept`]) would be heard at half speed, so past
//! [`STRETCH_FROM`] a track is played through the phase vocoder
//! (`stretch_dsp`). It is fed what the clips render at rate 1
//! ([`History`]), so everything a track plays (items with their own rate
//! and pitch, crossfades, takes) goes through one voice, after them.
//!
//! - **Made off the audio thread**: [`Slot`] is empty until the switch is
//!   turned on ([`KeepPitch::stretch`](crate::KeepPitch::stretch)), and
//!   filled there. The audio thread takes it without waiting.
//! - **Only what sounds costs**: with nothing to be heard within its
//!   reach, a voice sleeps, and starts again before the sound does.
//! - **Not all at once**: a voice works a hop (a quarter of its frame) at
//!   a time. Each track's hops fall on a different block ([`Paced::new`]'s
//!   `turn`), so a big song's work is spread over the blocks.
//! - **Leaving never clicks**: back at the song's own speed, the voice is
//!   faded out over what plays next ([`Paced::leave`]). Nor does coming
//!   from a correction, which may be heard off the playhead: that is
//!   faded out over the voice.

use std::sync::{Arc, Mutex, PoisonError, TryLockError};

use audio::AudioBuffer;
use stretch_dsp::pv::{Config, Source, Stretcher};
use time::Samples;
use transport::Run;

use crate::varispeed::{CROSSFADE, History, Render, SPLICE_AFTER};

/// How far from 1 a play rate is stretched rather than spliced.
pub const STRETCH_FROM: f64 = 0.02;
/// Frames played at a time: the stack buffers' size.
const PIECE: usize = 256;
/// Blocks are at least this long: the step between two tracks' turns.
const TURN: usize = 128;

/// Whether `rate`, its pitch kept, is stretched.
pub fn stretched(rate: f64) -> bool {
    (rate - 1.0).abs() > STRETCH_FROM
}

/// A player's vocoder, once there is one.
#[derive(Clone, Default)]
pub(crate) struct Slot(Arc<Mutex<Option<Box<Paced>>>>);

/// The same, held by who fills it: gone with its player.
pub(crate) struct Empty(std::sync::Weak<Mutex<Option<Box<Paced>>>>);

impl Slot {
    pub(crate) fn new() -> Slot {
        let slot = Slot::default();
        // On macOS the first lock of a std mutex allocates.
        drop(slot.0.lock().unwrap_or_else(PoisonError::into_inner));
        slot
    }

    pub(crate) fn empty(&self) -> Empty {
        Empty(Arc::downgrade(&self.0))
    }

    /// `with` its vocoder, if there is one and nobody is putting it there
    /// just now. Never waits.
    pub(crate) fn with<R>(&self, with: impl FnOnce(&mut Paced) -> R) -> Option<R> {
        let mut slot = match self.0.try_lock() {
            Ok(slot) => slot,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        slot.as_deref_mut().map(with)
    }
}

impl Empty {
    pub(crate) fn is_there(&self) -> bool {
        self.0.strong_count() > 0
    }

    /// Put a vocoder in, if there's none; whether the player is still there.
    pub(crate) fn fill(&self, frames_per_second: f64, turn: usize) -> bool {
        let Some(slot) = self.0.upgrade() else { return false };
        if slot.lock().unwrap_or_else(PoisonError::into_inner).is_none() {
            let made = Box::new(Paced::new(frames_per_second, turn));
            *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(made);
        }
        true
    }
}

/// One track's vocoder.
pub(crate) struct Paced {
    stretcher: Stretcher,
    frame: usize,
    hop: usize,
    reach_back: usize,
    /// Output frames it starts early, thrown away.
    early: usize,
    /// Whether it's sounding: its place is then the stretcher's.
    on: bool,
    /// Frames of the fade out done.
    left: u32,
    /// Frames of the fade in to go, over the splices heard until now.
    joining: u32,
}

impl Source for &History {
    fn read(&mut self, start: i64, left: &mut [f32], right: &mut [f32]) {
        for (k, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            (*l, *r) = self.kept(start + k as i64);
        }
    }
}

impl Paced {
    /// The vocoder of the `turn`th track.
    pub(crate) fn new(frames_per_second: f64, turn: usize) -> Paced {
        let config = Config::for_sample_rate(frames_per_second);
        let hop = config.frame / config.overlap;
        Paced {
            stretcher: Stretcher::new(config),
            frame: config.frame,
            hop,
            reach_back: config.reach_back(),
            early: turn * TURN % hop,
            on: false,
            left: 0,
            joining: 0,
        }
    }

    /// Stopped: the next play starts afresh.
    pub(crate) fn stop(&mut self) {
        self.on = false;
        self.joining = 0;
    }

    /// Whether it sounds and carries on at `place`.
    fn carries_on(&self, place: f64) -> bool {
        self.on && (place - self.stretcher.position()).abs() <= 2.0 * SPLICE_AFTER as f64
    }

    /// Have `history` hold what `frames` from `place` on are made of.
    fn feed(&self, history: &mut History, place: f64, frames: usize, run: &Run, render: &mut impl Render) {
        let ahead = (frames + self.frame / 2 + self.hop) as f64 * run.rate + (self.frame / 2) as f64;
        history.render_to((place + ahead).ceil() as i64, run, render);
    }

    /// Play `run` into `out`, stretched.
    pub(crate) fn play(&mut self, history: &mut History, run: &Run, out: &mut AudioBuffer, mut render: impl Render) {
        if history.is_spliced() && self.joining == 0 {
            // Back before it had left: from as far as it had got.
            self.joining = if self.on && self.left > 0 { self.left } else { CROSSFADE };
        }
        self.left = 0;
        let (mut left, mut right) = ([0.0f32; PIECE], [0.0f32; PIECE]);
        for from in (0..run.frames).step_by(PIECE) {
            let place = run.exact(from);
            let frames = (run.frames - from).min(PIECE as u32) as usize;
            let on = self.carries_on(place);
            let start = place - self.early as f64 * run.rate;
            if !on {
                history.reach(start.floor() as i64 - self.reach_back as i64 - 1);
            }
            self.feed(history, place, frames, run, &mut render);
            if history.silent_from(place as i64 - self.frame as i64) {
                self.on = false;
                self.joining = 0;
                history.unheard();
                continue;
            }
            if !on {
                self.stretcher.seek(start, run.rate, 1.0, &mut &*history);
                let mut early = self.early;
                while early > 0 {
                    let some = early.min(PIECE);
                    self.stretcher
                        .render(&mut left[..some], &mut right[..some], run.rate, 1.0, &mut &*history);
                    early -= some;
                }
                self.on = true;
            }
            self.stretcher
                .render(&mut left[..frames], &mut right[..frames], run.rate, 1.0, &mut &*history);
            let joining = self.joining.min(frames as u32);
            if joining > 0 {
                let spliced = Run {
                    offset: run.offset + from,
                    frames: joining,
                    position: Samples(place.floor() as i64),
                    fraction: place - place.floor(),
                    ..*run
                };
                history.play_kept(&spliced, out, &mut render);
            }
            for (channel, played) in [&left, &right].into_iter().enumerate() {
                let at = (run.offset + from) as usize;
                for (k, (out, played)) in out.channel_mut(channel).iter_mut().skip(at).zip(&played[..frames]).enumerate() {
                    // What `out` keeps of the splices.
                    let to_go = (self.joining as f32 - k as f32 - 0.5).max(0.0) / CROSSFADE as f32;
                    let kept = 0.5 - 0.5 * (core::f32::consts::PI * to_go).cos();
                    *out = *out * kept + played * (1.0 - kept);
                }
            }
            self.joining -= joining;
            if self.joining == 0 {
                history.unheard();
            }
        }
    }

    /// Fade out over `run`, which `out` already holds as it plays without
    /// stretching.
    pub(crate) fn leave(&mut self, history: &mut History, run: &Run, out: &mut AudioBuffer, mut render: impl Render) {
        let (mut left, mut right) = ([0.0f32; PIECE], [0.0f32; PIECE]);
        for from in (0..run.frames).step_by(PIECE) {
            let place = run.exact(from);
            if !self.carries_on(place) || self.left >= CROSSFADE {
                self.on = false;
                self.left = 0;
                return;
            }
            let frames = (run.frames - from).min(PIECE as u32).min(CROSSFADE - self.left) as usize;
            self.feed(history, place, frames, run, &mut render);
            self.stretcher
                .render(&mut left[..frames], &mut right[..frames], run.rate, 1.0, &mut &*history);
            for (channel, played) in [&left, &right].into_iter().enumerate() {
                let at = (run.offset + from) as usize;
                for (k, (out, played)) in out.channel_mut(channel).iter_mut().skip(at).zip(&played[..frames]).enumerate() {
                    let done = (self.left as f32 + k as f32 + 0.5) / CROSSFADE as f32;
                    let fade = 0.5 - 0.5 * (core::f32::consts::PI * done).cos();
                    *out = played + (*out - played) * fade;
                }
            }
            self.left += frames as u32;
        }
    }
}
