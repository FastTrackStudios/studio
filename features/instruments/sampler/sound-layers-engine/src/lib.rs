//! An instrument of layered sounds ([`sound_layers::Instrument`]: a drum
//! kit, or a keyboard) on the engine. Every layer is a sampler of its own,
//! so each has its own level, tuning, length, filters and place in time, and
//! one can be swapped while the others play on.
//!
//! The **controller** is handed whole instruments
//! ([`play`](SoundLayersController::play)): it works out what is new, loads
//! only the sounds that changed (on the caller's thread: not the screen's),
//! and sends the rest as numbers. The **processor** takes them at the start
//! of a block. Levels and filters glide to where they are set, a sound that
//! is swapped out fades, and what a change replaced goes back to the
//! controller to be freed.
//!
//! A layer set earlier than the strike can only be earlier than the others,
//! so everything waits for the earliest: that wait is the processor's
//! latency ([`latency`](SoundLayersController::latency)), 0 unless a layer
//! is shifted ahead.
//!
//! A key can also be struck by hand ([`strike`](SoundLayersController::strike)):
//! it sounds where the instrument sounds, and nowhere else.
//!
//! Ports: `midi` in, `out` and `main2` to `main16` ([`Audio`], stereo) for
//! the mics' outputs. Every MIDI channel plays the same instrument.

mod file;
mod follower;
mod load;
mod loader;
mod plan;
mod shelf;
mod slot;
#[cfg(test)]
mod tests;
mod tone;

use architect::rt::{self, Busy, Collector, GiveBack};
use audio::Audio;
use midi::{Midi, Turn};
use processor::{Inputs, Outputs, Port, Processor};
use sampler_dsp::engine::voice::Voice;
use sound_layers::{Cut, Instrument, MAX_LAYERS};
use time::Block;

pub use file::{FileError, open, save};
pub use follower::{Follower, written};
pub use load::{FindPack, Setup, Trouble, Why, on_this_computer};
pub use loader::{Loader, Tell};
pub use shelf::{articulations, drum_sounds};

use load::Seats;
use plan::Plan;
use slot::{Slot, What};

/// How many changes may be on their way at once (sent, or back and not yet
/// freed).
const IN_FLIGHT: usize = 16;

/// How many finished voices may be on their way back to be freed. Past it
/// (the control side not collecting), a voice is freed where it ends, on
/// the audio thread.
const FINISHED: usize = 256;

/// How long a sound that was swapped out takes to fade, in frames.
const SWAPPED_OUT: u32 = 1_024;

/// How fast a hit cuts what still rings, in frames.
const CUT: usize = 480;

/// What the controller sends: how everything plays now, and the layers that
/// come and go with it.
struct Change {
    plan: Plan,
    /// Seat by seat, the layer that takes it. Once taken, the one that was
    /// there, which fades out here.
    seats: Vec<(usize, Option<Box<Slot>>)>,
    /// How long what is in `seats` still sounds.
    fading: u32,
}

/// The controllers and the pitch wheel where they were last put: what a
/// layer that comes in later is told.
struct Moved {
    controllers: [u8; 120],
    wheel: Option<[u8; 3]>,
}

impl Default for Moved {
    fn default() -> Moved {
        Moved {
            controllers: [sampler_bank::UNMOVED; 120],
            wheel: None,
        }
    }
}

impl Moved {
    fn hear(&mut self, message: [u8; 3]) {
        match message {
            [status, sampler_bank::RESET_ALL_CONTROLLERS, _] if status & 0xf0 == 0xb0 => {
                self.wheel = None;
                sampler_bank::reset(&mut self.controllers);
            }
            [status, controller, value] if status & 0xf0 == 0xb0 => {
                if let Some(at) = self.controllers.get_mut(usize::from(controller)) {
                    *at = value & 0x7f;
                }
            }
            [status, ..] if status & 0xf0 == 0xe0 => self.wheel = Some(message),
            _ => {}
        }
    }

    fn tell(&self, slot: &mut Slot) {
        for (controller, value) in sampler_bank::told(&self.controllers) {
            slot.told(controller, value);
        }
        if let Some(wheel) = self.wheel {
            slot.control(wheel);
        }
    }
}

/// The player: every layer of one instrument, played from MIDI.
#[architect::processor(name = "sound layers")]
pub struct SoundLayers {
    #[command(capacity = 16)]
    changes: Box<Change>,
    /// A key struck by hand, on the screen, and how hard.
    #[command(capacity = 64)]
    strikes: (u8, u8),
    /// What the control side knows of what is loaded.
    #[control]
    seats: Seats,
    /// Changes whose layers fade, or are done, back to be freed.
    returns: GiveBack<Box<Change>>,
    #[control]
    collector: Collector<Box<Change>>,
    /// Voices that ended, back to be freed.
    voices_back: GiveBack<Voice>,
    #[control]
    voice_collector: Collector<Voice>,
    #[init(Plan::default())]
    plan: Plan,
    /// The layers, each in the seat the controller gave it.
    #[init(std::iter::repeat_with(|| None).take(MAX_LAYERS).collect())]
    slots: Vec<Option<Box<Slot>>>,
    /// Changes whose swapped-out layers still fade.
    #[init(std::array::from_fn(|_| None))]
    leaving: [Option<Box<Change>>; IN_FLIGHT],
    #[init(Moved::default())]
    moved: Moved,
    /// The latency the graph has compensated for, once it has said so.
    #[init(None)]
    granted: Option<u32>,
    /// Frames played since it was made: its own clock, which never jumps.
    #[init(0)]
    now: u64,
    max_frames: u32,
    /// How long a key struck by hand is held: a second.
    held: u64,
    /// True for an export only. Played live it never waits on disk.
    #[init(false)]
    offline: bool,
    #[init(None)]
    ahead: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// How many changes have been taken.
    #[measure]
    pub taken: u64,
}

const PORTS: &[Port] = &[
    Port::input::<Midi>("midi"),
    Port::output::<Audio>("out"),
    Port::output::<Audio>("main2"),
    Port::output::<Audio>("main3"),
    Port::output::<Audio>("main4"),
    Port::output::<Audio>("main5"),
    Port::output::<Audio>("main6"),
    Port::output::<Audio>("main7"),
    Port::output::<Audio>("main8"),
    Port::output::<Audio>("main9"),
    Port::output::<Audio>("main10"),
    Port::output::<Audio>("main11"),
    Port::output::<Audio>("main12"),
    Port::output::<Audio>("main13"),
    Port::output::<Audio>("main14"),
    Port::output::<Audio>("main15"),
    Port::output::<Audio>("main16"),
];

impl SoundLayers {
    /// A player that plays nothing until it is handed an instrument.
    #[must_use]
    #[allow(clippy::new_ret_no_self, reason = "a processor's pair, as the assemblies make every engine's")]
    pub fn new(setup: Setup) -> (SoundLayersController, SoundLayersProcessor) {
        let (collector, returns) = rt::give_back(IN_FLIGHT);
        let (voice_collector, voices_back) = rt::give_back(FINISHED);
        let (max_frames, held) = (setup.max_frames, u64::from(setup.rate));
        SoundLayers::pair(
            Seats::new(setup),
            returns,
            collector,
            voices_back,
            voice_collector,
            max_frames,
            held,
        )
    }
}

impl SoundLayersController {
    /// Play `instrument` from the next block on, going on from what plays
    /// now: only the sounds that are new are loaded, here, on the calling
    /// thread. Returns what couldn't be: those layers are silent, or lack a
    /// hit, and the rest plays.
    ///
    /// # Errors
    ///
    /// [`Busy`] when the real-time side hasn't taken the last changes yet:
    /// nothing has changed; hand it the newest instrument again after its
    /// next block.
    pub fn play(&self, instrument: &Instrument) -> Result<Vec<Trouble>, Busy> {
        let mut seats = self.seats.lock();
        self.collector.lock().reserve()?;
        let arrivals = seats.follow(instrument);
        let change = Change {
            plan: seats.plan(instrument),
            seats: arrivals,
            fading: SWAPPED_OUT,
        };
        // `reserve` keeps the changes in flight within the queue's capacity,
        // so the send has room.
        let _ = self.send_changes(Box::new(change));
        Ok(seats.troubles(instrument))
    }

    /// Strike `key` at the next block, `velocity` hard, and let go of it a
    /// second later. It is never waited for: with 64 of them waiting, one
    /// more isn't heard.
    pub fn strike(&self, key: u8, velocity: u8) {
        // Full: the block that would play them doesn't come.
        let _ = self.send_strikes((key, velocity));
    }

    /// Look again for the sounds that couldn't be loaded, at the next
    /// [`play`](Self::play): a pack was installed, a disk is back.
    pub fn look_again(&self) {
        self.seats.lock().look_again();
    }

    /// How many frames late the last instrument handed over plays, so that
    /// its earliest layer can be as early as it's set.
    #[must_use]
    pub fn latency(&self) -> u32 {
        self.seats.lock().lead()
    }

    /// Free what has come back. Returns how much. Call it on a timer too: a
    /// voice that ended is freed here.
    pub fn collect(&self) -> usize {
        self.collector.lock().collect() + self.voice_collector.lock().collect()
    }
}

impl SoundLayersProcessor {
    /// The control side publishes arming and monitoring changes here.
    pub fn follow_partition(&mut self, ahead: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>) {
        self.ahead = ahead;
    }

    /// Called when constructing an offline graph, before any instrument
    /// arrives.
    pub fn set_offline(&mut self, offline: bool) {
        self.offline = offline;
    }

    fn take_changes(&mut self) {
        let mut taken = 0;
        while let Some(mut change) = self.changes.pop() {
            std::mem::swap(&mut self.plan, &mut change.plan);
            let mut fades = false;
            for (seat, slot) in &mut change.seats {
                let Some(place) = self.slots.get_mut(*seat) else { continue };
                std::mem::swap(place, slot);
                if let Some(new) = place {
                    self.moved.tell(new);
                    if let Some(old) = slot {
                        new.take_waiting(old);
                    }
                }
                if let Some(old) = slot {
                    old.leave(SWAPPED_OUT as usize);
                    fades = true;
                }
            }
            for (slot, layer) in self.slots.iter_mut().zip(&self.plan.layers) {
                if let (Some(slot), Some(layer)) = (slot, layer) {
                    slot.follow(layer);
                }
            }
            match self.leaving.iter_mut().find(|place| place.is_none()) {
                Some(place) if fades => *place = Some(change),
                _ => self.returns.give(change),
            }
            taken += 1;
        }
        if taken > 0 {
            self.taken.set(self.taken.get() + taken);
        }
    }

    fn take_strikes(&mut self) {
        while let Some((key, velocity)) = self.strikes.pop() {
            self.hear(self.now, [0x90, key & 0x7f, velocity.clamp(1, 127)], None);
            self.hear(self.now + self.held, [0x80, key & 0x7f, 0], None);
        }
    }

    /// One MIDI message at `at`, on this processor's clock, to the layers it
    /// is for.
    fn hear(&mut self, at: u64, message: [u8; 3], turn: Option<Turn>) {
        let lead = self.granted.unwrap_or(self.plan.lead);
        match message {
            [status, key, velocity] if status & 0xf0 == 0x90 && velocity > 0 => self.strike(at, lead, (key, velocity), turn),
            [status, key, velocity] if matches!(status & 0xf0, 0x80 | 0x90) => {
                for slot in self.slots.iter_mut().flatten() {
                    slot.wait_release(at, lead, key, velocity);
                }
            }
            _ => {
                self.moved.hear(message);
                for slot in self.slots.iter_mut().flatten() {
                    slot.wait(at, lead, What::Control(message));
                }
            }
        }
    }

    fn strike(&mut self, at: u64, lead: u32, (key, velocity): (u8, u8), turn: Option<Turn>) {
        let slots = &mut self.slots;
        for hit in self.plan.hits.iter().filter(|hit| (hit.low_key..=hit.high_key).contains(&key)) {
            if hit.cut != Cut::Nothing {
                for &seat in &hit.of_part {
                    if let Some(slot) = &mut slots[seat] {
                        slot.wait(at, lead, What::Cut);
                    }
                }
            }
            if hit.cut == Cut::RingingOnly {
                continue;
            }
            let played = hit.strength.played(velocity);
            for &(seat, sound) in &hit.sounds {
                let (Some(slot), Some(layer)) = (&mut slots[seat], &self.plan.layers[seat]) else {
                    continue;
                };
                let share = layer.strengths.share(played) * layer.keys.share(f32::from(key));
                // How hard this layer's sampler is struck: `None`, not at all.
                let heard = |velocity: u8| {
                    let played = hit.strength.played(velocity);
                    (layer.strengths.share(played) > 0.0).then(|| played.round().clamp(1.0, 127.0) as u8)
                };
                if share > 0.0 {
                    let strike = What::Strike {
                        struck: key,
                        velocity: played.round().clamp(1.0, 127.0) as u8,
                        sound,
                        // Two layers sharing a strike are as loud together
                        // as either alone.
                        gain: share.sqrt(),
                        turn: turn.map(|turn| turn.heard(heard)),
                    };
                    slot.wait(at, lead, strike);
                }
            }
        }
    }

    fn play_block(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let _reads = self.offline.then(sampler_bank::offline_reads);
        self.take_changes();
        self.take_strikes();
        let frames = block.frames.min(self.max_frames);
        if let Some(midi) = inputs.get::<Midi>(0) {
            for event in midi.iter() {
                self.hear(self.now + u64::from(event.offset.min(frames)), event.bytes, event.turn);
            }
        }
        let voices_back = &mut self.voices_back;
        for slot in self.slots.iter_mut().flatten() {
            slot.render(self.now, frames as usize, outputs);
            slot.take_finished(&mut |voice| voices_back.give(voice));
        }
        for place in &mut self.leaving {
            let Some(change) = place else { continue };
            for slot in change.seats.iter_mut().filter_map(|(_, slot)| slot.as_mut()) {
                slot.render(self.now, frames as usize, outputs);
            }
            change.fading = change.fading.saturating_sub(frames);
            if change.fading == 0
                && let Some(done) = place.take()
            {
                self.returns.give(done);
            }
        }
        self.now += u64::from(frames);
    }
}

impl Processor for SoundLayersProcessor {
    fn name(&self) -> &'static str {
        "sound layers"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn latency(&self) -> u32 {
        self.granted.unwrap_or(self.plan.lead)
    }

    /// The graph compensates `frames` from this block: the layers move to
    /// it now.
    fn compensate(&mut self, frames: u32) {
        self.granted = Some(frames);
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let ahead = self
            .ahead
            .as_ref()
            .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire));
        sampler_bank::in_partition(ahead, || self.play_block(block, inputs, outputs));
    }
}
