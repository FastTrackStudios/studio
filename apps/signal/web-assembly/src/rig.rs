//! A live rig in the browser: a profile's patches built by the registry's
//! browser half ([`crate::effects`]) and run by `signal-engine`'s patches,
//! as the native engine runs them (`studio-engine`'s `rig`), driven here
//! by hand a block at a time (an AudioWorklet's 128 frames) instead of by
//! the engine's graph.
//!
//! The control side ([`PatchesControl`]) and the audio side live in one
//! wasm instance in the worklet's scope: a control call (a switch, a value,
//! a bypass) arrives as a port message between two `process` calls, so
//! nothing here waits or locks against the audio side.

use std::sync::Arc;

use audio::{Audio, AudioBuffer};
use midi::{Midi, MidiEvent};
use processor::Format;
use signal::Patches;
use signal_engine::patches::{Loads, Making, PatchesControl, PatchesProcessor};
use signal_engine::rack;
use signal_performance::{Profile, RigError};
use time::{Block, SampleRate};

use crate::effects::{self, Assets};

/// A rig loaded and playing.
pub struct WebRig {
    control: Arc<PatchesControl>,
    processor: PatchesProcessor,
    buffers: processor::Rig,
    rate: SampleRate,
    max_frames: u32,
    /// The frame the next block starts at.
    frame: u64,
}

/// What a rig's state may be: a whole profile, or patches alone (as a
/// Signal fx's state holds them; studio-engine's `rig::patches_in`).
///
/// # Errors
///
/// Neither, or an invalid profile.
pub fn patches_of(json: &str) -> Result<Patches, String> {
    if let Ok(profile) = serde_json::from_str::<Profile>(json) {
        profile.validate().map_err(|why| why.to_string())?;
        return Ok(profile.rig_patches());
    }
    serde_json::from_str::<Patches>(json).map_err(|why| format!("neither a profile nor patches: {why}"))
}

impl WebRig {
    /// `patches` built at `rate` for blocks of up to `max_frames`, their
    /// files from `assets`.
    ///
    /// # Errors
    ///
    /// No patches, a block that can't be made here, or one taking no sound.
    pub fn load(patches: &Patches, assets: Arc<Assets>, rate: u32, max_frames: u32) -> Result<WebRig, RigError> {
        let rate = SampleRate::new(rate).map_err(|why| RigError::NotStarted { why: why.to_string() })?;
        let making = Making {
            rate,
            max_frames,
            far: false,
        };
        let make = effects::make_block(assets);
        let (control, processor) = signal_engine::patches::build_loading(patches, Loads::Near, making, make)?;
        let format = Format {
            max_frames,
            channels: 2,
            events: 2 * rack::EVENTS as u32,
        };
        let buffers = processor::Rig::new(&processor, &format);
        Ok(WebRig {
            control,
            processor,
            buffers,
            rate,
            max_frames,
            frame: 0,
        })
    }

    /// What the screen, the switches and the macros reach.
    #[must_use]
    pub fn control(&self) -> &Arc<PatchesControl> {
        &self.control
    }

    /// The rate it plays at, Hz.
    #[must_use]
    pub fn rate(&self) -> u32 {
        self.rate.hz()
    }

    /// One block: the instrument's `input` (mono, as a guitar comes in)
    /// through the playing patch into `left` and `right`. Longer than
    /// `max_frames` is split. Real-time safe (no allocation).
    pub fn process(&mut self, input: &[f32], left: &mut [f32], right: &mut [f32]) {
        self.play(input, &[], left, right);
    }

    /// The same, with the `keys` played in it, in time order. A rig with no
    /// instrument hears none: a keyboard that happens to be plugged in must
    /// not move the notes a guitar rig's pitch corrector goes to. Real-time
    /// safe.
    pub fn play(&mut self, input: &[f32], keys: &[MidiEvent], left: &mut [f32], right: &mut [f32]) {
        let frames = input.len().min(left.len()).min(right.len());
        let keys = if !keys.is_empty() && self.processor.has_an_instrument() {
            keys
        } else {
            &[]
        };
        let mut at = 0;
        while at < frames {
            let len = (frames - at).min(self.max_frames as usize);
            if let Some(into) = self.buffers.input::<Midi>(1) {
                into.clear();
                for key in rack::within(keys, at, at + len, frames) {
                    into.push(key);
                }
            }
            self.run(&input[at..at + len], &mut left[at..at + len], &mut right[at..at + len]);
            at += len;
        }
    }

    fn run(&mut self, input: &[f32], left: &mut [f32], right: &mut [f32]) {
        let frames = input.len();
        if let Some(into) = self.buffers.input::<Audio>(0) {
            fill(into, input);
        }
        let block = Block::new(self.frame, frames as u32, self.rate);
        self.buffers.run(&mut self.processor, &block);
        self.frame += frames as u64;
        match self.buffers.output::<Audio>(0) {
            Some(out) => {
                left.copy_from_slice(&out.channel(0)[..frames]);
                right.copy_from_slice(&out.channel(1.min(out.channels() - 1))[..frames]);
            }
            None => {
                left.fill(0.0);
                right.fill(0.0);
            }
        }
    }
}

/// `input` into both channels of `buffer` (a mono instrument heard on both
/// sides, as the engine hands a mono input to a stereo chain).
fn fill(buffer: &mut AudioBuffer, input: &[f32]) {
    for channel in buffer.channels_mut() {
        channel[..input.len()].copy_from_slice(input);
    }
}
