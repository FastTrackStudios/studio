//! Whether a hosted plug-in puts out silence while it hears sound.
//!
//! A plug-in that loads and runs but has no licence (or a trial that ended)
//! often answers every block with zeros: the mix goes quiet and nothing
//! says why. [`Watched`] wraps the plug-in's processor and compares, each
//! block, the loudest sample of its sound in with the loudest of its sound
//! out; its [`SilenceWatch`] (shared with the control side, lock-free) holds
//! how long it has put out nothing since it first heard sound, without a
//! block of sound out between. [`SilenceWatch::verdict`] says when that is
//! long enough to tell someone, once.
//!
//! - **Heard:** the sound in peaks above [`HEARD`] (−60 dBFS); quieter
//!   input says nothing (a gate shutting on bleed, a fade's end). From the
//!   first block it hears, every block it answers with silence counts, so
//!   a drum track's few loud milliseconds a beat are enough.
//! - **Silent:** every sample out is exactly zero, or below [`SILENT`]
//!   (−140 dBFS): what a muted plug-in writes, not what a quiet one does.
//! - **Not watched:** a plug-in with any output but sound (MIDI out: a
//!   drum trigger), which may put out no sound by design.
//! - **Sounding:** anything out above it, whatever came in: the run of
//!   silence starts again, and a plug-in that has ever sounded is never
//!   called silent after a pause (a reverb's tail ending, a gate closed).
//!
//! Real-time safe: [`Watched::process`] reads two ports and stores two
//! atomics; it allocates nothing and takes no lock.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{boxed::Box, sync::Arc};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use audio::Audio;
use processor::{Direction, Inputs, Outputs, Port, Processor};
use time::Block;

/// The loudest input sample that counts as hearing sound: −60 dBFS.
pub const HEARD: f32 = 0.001;
/// The loudest output sample that still counts as silence: −140 dBFS.
pub const SILENT: f32 = 1e-7;
/// How long a plug-in must hear sound and put out silence before it is
/// said: two seconds of it, with no sound out between.
pub const SAY_AFTER_SECONDS: f64 = 2.0;

/// What a watched plug-in has been doing, shared between its processor and
/// whoever reads it. A clone is the same watch.
#[derive(Clone, Debug, Default)]
pub struct SilenceWatch(Arc<Shared>);

#[derive(Debug, Default)]
struct Shared {
    /// Frames of silence put out since it first heard sound.
    silent_frames: AtomicU64,
    /// It has heard sound at least once.
    heard: AtomicBool,
    /// It has put out sound at least once.
    sounded: AtomicBool,
    /// [`SilenceWatch::verdict`] has said it.
    said: AtomicBool,
}

/// Why a plug-in is said to be silent: how long it heard sound and put out none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Silent {
    pub seconds: f64,
}

impl SilenceWatch {
    #[must_use]
    pub fn new() -> SilenceWatch {
        SilenceWatch::default()
    }

    /// One block's loudest samples in and out, `frames` long (what
    /// [`Watched`] records each block).
    pub fn record(&self, frames: u64, loudest_in: f32, loudest_out: f32) {
        if loudest_out > SILENT {
            self.0.sounded.store(true, Ordering::Relaxed);
            self.0.silent_frames.store(0, Ordering::Relaxed);
        } else {
            if loudest_in > HEARD {
                self.0.heard.store(true, Ordering::Relaxed);
            }
            if self.0.heard.load(Ordering::Relaxed) {
                self.0.silent_frames.fetch_add(frames, Ordering::Relaxed);
            }
        }
    }

    /// How long it has put out silence since it first heard sound, at
    /// `rate` frames a second; zero once it has ever sounded.
    #[must_use]
    pub fn silent_seconds(&self, rate: f64) -> f64 {
        if self.0.sounded.load(Ordering::Relaxed) || rate <= 0.0 {
            return 0.0;
        }
        self.0.silent_frames.load(Ordering::Relaxed) as f64 / rate
    }

    /// Whether to tell someone now: [`SAY_AFTER_SECONDS`] of silence heard
    /// into, and not said before. Says it once (a plug-in that later sounds
    /// is no longer silent, and isn't said again).
    #[must_use]
    pub fn verdict(&self, rate: f64) -> Option<Silent> {
        let seconds = self.silent_seconds(rate);
        if seconds < SAY_AFTER_SECONDS || self.0.said.swap(true, Ordering::Relaxed) {
            return None;
        }
        Some(Silent { seconds })
    }
}

/// A processor watched by a [`SilenceWatch`]: itself in every way, its
/// sound in (its first audio input) and out (its first audio output)
/// measured each block.
pub struct Watched {
    inner: Box<dyn Processor>,
    watch: SilenceWatch,
    /// Its first audio input's and output's places among its inputs and outputs.
    sound_in: Option<usize>,
    sound_out: Option<usize>,
}

impl Watched {
    #[must_use]
    pub fn new(inner: Box<dyn Processor>, watch: SilenceWatch) -> Watched {
        let first_audio = |direction: Direction| {
            inner
                .ports()
                .iter()
                .filter(|port| port.direction == direction)
                .position(|port| port.kind == processor::Kind::of::<Audio>())
        };
        // A plug-in that puts out anything but sound (MIDI: a drum trigger)
        // may answer its sound with silence by design: not watched.
        let only_sound_out = inner
            .ports()
            .iter()
            .filter(|port| port.direction == Direction::Output)
            .all(|port| port.kind == processor::Kind::of::<Audio>());
        let (sound_in, sound_out) = (
            first_audio(Direction::Input),
            first_audio(Direction::Output).filter(|_| only_sound_out),
        );
        Watched {
            inner,
            watch,
            sound_in,
            sound_out,
        }
    }
}

/// The loudest sample of `audio`'s first `frames` frames, every channel.
fn loudest(audio: &<Audio as processor::Media>::Buffer, frames: usize) -> f32 {
    (0..audio.channels())
        .flat_map(|channel| audio.channel(channel).iter().take(frames))
        .fold(0.0_f32, |most, sample| most.max(sample.abs()))
}

impl Processor for Watched {
    fn restart_dynamics(&mut self, rolling: bool) {
        self.inner.restart_dynamics(rolling);
    }

    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn ports(&self) -> &[Port] {
        self.inner.ports()
    }

    fn latency(&self) -> u32 {
        self.inner.latency()
    }

    fn never_ahead(&self) -> bool {
        self.inner.never_ahead()
    }

    fn compensate(&mut self, frames: u32) {
        self.inner.compensate(frames);
    }

    fn automation(&self, index: u32) -> processor::Automation {
        self.inner.automation(index)
    }

    fn automate(&mut self, at: u64, index: u32, value: f64) {
        self.inner.automate(at, index, value);
    }

    fn release_automation(&mut self) {
        self.inner.release_automation();
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let frames = block.frames as usize;
        let heard = self
            .sound_in
            .and_then(|at| inputs.get::<Audio>(at))
            .map_or(0.0, |audio| loudest(audio, frames));
        self.inner.process(block, inputs, outputs);
        let Some(out) = self.sound_out.and_then(|at| outputs.get_mut::<Audio>(at)) else {
            return;
        };
        let loudest_out = loudest(out, frames);
        self.watch.record(u64::from(block.frames), heard, loudest_out);
    }

    fn status(&self) -> processor::sleep::Status {
        self.inner.status()
    }
}

#[cfg(test)]
mod tests;
