//! An effect slot in the graph. The assembly makes the effect's own
//! processor (a built-in, a hosted plug-in's, a signal chain) and puts it in
//! an [`EffectSlot`], which the graph runs in its place: same name, same
//! ports, same latency. What the slot adds is what `fx_chain::Slot` says
//! beside the effect:
//!
//! - **Wet**: `out = wet × effect + (1 − wet) × dry`, the dry sound taken
//!   from the slot's `in` and **delayed by the effect's latency**, so the
//!   two are aligned (a 64-frame effect at half wet doesn't comb).
//! - **Bypass, without a click**: bypassing moves the effect's share to 0
//!   over [`FADE_SECONDS`] (10 ms), a straight line, frame by frame; turning
//!   it back on moves it back the same way. Wet changes move the same way,
//!   so nothing steps. A bypassed effect keeps running (a reverb's tail
//!   and an instrument's voices stay where they'd be).
//! - **A bypassed slot adds no latency**, as the old engine's didn't
//!   (`render/offline.rs`, `prime`: a disabled FX's latency isn't counted):
//!   the assembly has the graph compensate 0 for it, and its effect's
//!   again when it's turned back on, and the graph moves every path around
//!   it on the block that happens, each faded ([`FADE_FRAMES`], as the old
//!   engine's lines were), never cut. The slot's own dry line moves with it,
//!   crossfaded over as long. A bypassed effect isn't told the 0: it keeps
//!   the latency it was last given, and is told its own again when it's on.
//! - **A latency that changes**: the slot is the processor the graph
//!   compensates, so it hears [`Processor::compensate`] and passes it to
//!   the effect; its dry line, made as long as the most latency the effect
//!   can have ([`EffectSlot::with_most_latency`]), is read at the latency
//!   granted.
//! - Exactly the effect at full share, exactly the dry sound at none: the
//!   mix is only worked out while the share is between.
//!
//! An instrument takes no sound in, so its dry sound is silence: bypassed,
//! it fades out. [`Unavailable`] is the node for an effect the engine
//! couldn't make (not found, its host gone): it passes its sound through,
//! named "unavailable" in the meters, so a missing plug-in is heard as a
//! dry track and seen, never a silent drop.

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, Ordering},
};

use audio::Audio;
use midi::Midi;
use processor::{Direction, Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};

/// How long bypassing (and a wet change) takes, in seconds.
pub const FADE_SECONDS: f64 = 0.01;

/// How long the dry line's move to another latency is crossfaded, frames
/// (the graph's lines', the old engine's: Ardour's `FADE_LEN`).
pub const FADE_FRAMES: usize = 128;

/// What the slot is told: how much of the effect is heard, 0 to 1 (its
/// wet, or 0 while bypassed).
#[derive(Clone)]
pub struct EffectSlotController {
    share: Arc<AtomicU32>,
    bypassed: Arc<AtomicBool>,
}

impl EffectSlotController {
    /// Follow the slot: on and `wet`, or bypassed. Never waits.
    pub fn follow(&self, enabled: bool, wet: f64) {
        let share = if enabled { wet.clamp(0.0, 1.0) as f32 } else { 0.0 };
        self.share.store(share.to_bits(), Ordering::Relaxed);
        self.bypassed.store(!enabled, Ordering::Relaxed);
    }
}

/// An effect in its slot.
pub struct EffectSlot {
    effect: Box<dyn Processor>,
    share: Arc<AtomicU32>,
    bypassed: Arc<AtomicBool>,
    /// The share heard on the last frame.
    now: f32,
    /// How far the share moves in a frame.
    step: f32,
    /// Which input is the sound in, and which output the sound out.
    sound_in: Option<usize>,
    sound_out: Option<usize>,
    /// The dry sound, one ring per channel, as long as the most latency
    /// the effect can have…
    lines: Vec<Vec<f32>>,
    at: usize,
    /// …read this far back: the latency compensated now…
    delay: usize,
    /// …crossfaded from this far back over the frames left, after a move.
    was: usize,
    fading: usize,
}

/// Where the port called `name`, of sound, sits among the ports facing
/// `direction`.
fn sound_port(ports: &[Port], direction: Direction, name: &str) -> Option<usize> {
    let mut facing = ports.iter().filter(|port| port.direction == direction);
    facing.position(|port| port.name == name && port.kind.is::<Audio>())
}

impl EffectSlot {
    /// `effect` in a slot at `rate`, for up to `channels` channels, its
    /// share starting at `enabled` and `wet` (no fade at the start).
    pub fn new(effect: Box<dyn Processor>, rate: SampleRate, channels: u16, enabled: bool, wet: f64) -> (EffectSlotController, EffectSlot) {
        let most = effect.latency();
        EffectSlot::with_most_latency(effect, rate, channels, enabled, wet, most)
    }

    /// As [`new`](Self::new), for an effect whose latency can change while it
    /// plays, up to `most` frames: the dry line is made that long, so a
    /// change never allocates.
    pub fn with_most_latency(
        effect: Box<dyn Processor>,
        rate: SampleRate,
        channels: u16,
        enabled: bool,
        wet: f64,
        most: u32,
    ) -> (EffectSlotController, EffectSlot) {
        let controller = EffectSlotController {
            share: Arc::new(AtomicU32::new(0)),
            bypassed: Arc::new(AtomicBool::new(!enabled)),
        };
        controller.follow(enabled, wet);
        let latency = (most as usize).max(effect.latency() as usize);
        // Bypassed, it starts adding none.
        let delay = if enabled { effect.latency() as usize } else { 0 };
        let ports = effect.ports();
        let slot = EffectSlot {
            sound_in: sound_port(ports, Direction::Input, "in"),
            sound_out: sound_port(ports, Direction::Output, "out"),
            now: f32::from_bits(controller.share.load(Ordering::Relaxed)),
            step: (1.0 / (FADE_SECONDS * f64::from(rate.hz()))).min(1.0) as f32,
            lines: (0..channels).map(|_| vec![0.0; latency]).collect(),
            at: 0,
            delay,
            was: delay,
            fading: 0,
            share: controller.share.clone(),
            bypassed: controller.bypassed.clone(),
            effect,
        };
        (controller, slot)
    }
}

impl Processor for EffectSlot {
    fn name(&self) -> &'static str {
        self.effect.name()
    }

    fn ports(&self) -> &[Port] {
        self.effect.ports()
    }

    /// The latency compensated for it: its effect's, or none while it's
    /// bypassed.
    fn latency(&self) -> u32 {
        self.delay as u32
    }

    /// The graph compensates `frames` from this block: the dry sound moves
    /// to it (crossfaded), and the effect too unless it's bypassed (a
    /// bypassed slot's 0 isn't its effect's latency).
    fn compensate(&mut self, frames: u32) {
        if !self.bypassed.load(Ordering::Relaxed) {
            self.effect.compensate(frames);
        }
        let delay = (frames as usize).min(self.lines.first().map_or(0, Vec::len));
        if delay != self.delay {
            self.was = self.delay;
            self.delay = delay;
            self.fading = FADE_FRAMES;
        }
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        self.effect.process(block, inputs, outputs);
        let target = f32::from_bits(self.share.load(Ordering::Relaxed));
        let dry = self.sound_in.and_then(|n| inputs.get::<Audio>(n));
        let Some(out) = self.sound_out.and_then(|n| outputs.get_mut::<Audio>(n)) else { return };
        let frames = (block.frames as usize).min(out.frames());
        let length = self.lines.first().map_or(0, Vec::len);
        let settled = self.now == target && target == 1.0;
        for k in 0..frames {
            if self.now != target {
                self.now = if self.now < target {
                    (self.now + self.step).min(target)
                } else {
                    (self.now - self.step).max(target)
                };
            }
            let share = self.now;
            for (channel, line) in self.lines.iter_mut().enumerate().take(out.channels()) {
                let input = dry.map_or(0.0, |dry| dry.channel(channel.min(dry.channels().saturating_sub(1))).get(k).copied().unwrap_or(0.0));
                // The dry sound as it was the effect's latency ago.
                let delayed = if length == 0 {
                    input
                } else {
                    let read = |delay: usize| if delay == 0 { input } else { line[(self.at + length - delay) % length] };
                    let (now, then) = (read(self.delay), read(self.was));
                    line[self.at] = input;
                    if self.fading > 0 {
                        // From the old read position to the new, a straight line.
                        let g = (FADE_FRAMES - self.fading + 1) as f32 / (FADE_FRAMES + 1) as f32;
                        then + (now - then) * g
                    } else {
                        now
                    }
                };
                if settled || share == 1.0 {
                    continue;
                }
                let Some(sample) = out.channel_mut(channel).get_mut(k) else { continue };
                *sample = if share == 0.0 { delayed } else { *sample * share + delayed * (1.0 - share) };
            }
            if length > 0 {
                self.at = (self.at + 1) % length;
            }
            self.fading = self.fading.saturating_sub(1);
        }
    }
}

/// The node for an effect that couldn't be made: whatever sound comes in
/// passes through, and it has the ports the slot was wired for (an
/// instrument's `midi`, with no sound in, plays silence).
pub struct Unavailable {
    ports: &'static [Port],
}

const THROUGH: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];
const INSTRUMENT: &[Port] = &[Port::input::<Midi>("midi"), Port::output::<Audio>("out")];
const BOTH: &[Port] = &[Port::input::<Audio>("in"), Port::input::<Midi>("midi"), Port::output::<Audio>("out")];

impl Unavailable {
    /// In place of an effect taking sound, MIDI, or both.
    pub const fn new(sound_in: bool, midi_in: bool) -> Unavailable {
        Unavailable {
            ports: match (sound_in, midi_in) {
                (true, true) => BOTH,
                (false, true) => INSTRUMENT,
                (_, false) => THROUGH,
            },
        }
    }
}

impl Default for Unavailable {
    /// In place of an effect.
    fn default() -> Unavailable {
        Unavailable::new(true, false)
    }
}

impl Processor for Unavailable {
    fn name(&self) -> &'static str {
        "unavailable"
    }

    fn ports(&self) -> &[Port] {
        self.ports
    }

    /// One block: a copy. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let sound_in = sound_port(self.ports, Direction::Input, "in");
        if let (Some(input), Some(out)) = (sound_in.and_then(|n| inputs.get::<Audio>(n)), outputs.get_mut::<Audio>(0)) {
            <Audio as processor::Media>::merge(out, input, block.frames);
        }
    }
}
