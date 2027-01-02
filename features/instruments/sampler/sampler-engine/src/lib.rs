//! The sampler on the engine: a [`processor::Processor`] that owns a
//! [`SamplerBank`] and plays the MIDI it's handed, to the sample.
//!
//! A controller/processor pair. The **controller** takes a bank configured
//! on the control side (loaded, routed, its articulations set; for example
//! with `SamplerRig` and [`SamplerRig::take_bank`]) and hands it over whole.
//! The **processor** swaps it in at the start of the next block and sends
//! the bank it replaces back, to be freed on the control side. Then it plays
//! the block: it renders the bank up to each MIDI message's frame, gives the
//! bank the message, and carries on, so a note starts on the frame it was
//! sent for. It never loads, allocates, frees, locks or waits: not when a
//! note starts (the voice engine's sustain note-on borrows its ids and
//! keeps its envelopes inline), nor when a voice ends (the bank keeps
//! finished voices and the processor sends them back, to be freed by
//! [`SamplerController::collect`], which the control side calls on a timer
//! as well as when it changes something), nor when a parameter is set or a
//! bank swapped in. `tests/real_time.rs` and `tests/no_alloc.rs` prove it.
//!
//! This is the job today's `SamplerRig` did on the old engine through a
//! `BankInstrument` that locked the bank on the audio thread and applied a
//! block's MIDI at its start.
//!
//! Its parameters are the `sampler` contract's (`sampler::parameters()`:
//! gain, pan, tuning, envelope; a parameter's place there is its number on
//! an effect slot). They're set through the **controller**, which keeps
//! them as plain values ([`Values`]) and publishes them; the **processor**
//! takes the newest at the start of a block and hands the bank its
//! [`Playback`] ([`playback`]), as it does a bank swapped in.
//!
//! Ports: `midi` in ([`Midi`]), `out` ([`Audio`], the bank's stereo mix: the
//! left channel on channel 0, the right on channel 1), and `main2` through `main16` for routed preset returns. Latency: none (the
//! bank plays live; document mode's look-ahead is its offline render).

use architect::rt::{self, Busy, Collector, GiveBack};
use audio::Audio;
use midi::{Midi, Turn};
use parameters::{Normalized, Parameter, ParameterId};
use processor::{Inputs, Outputs, Port, Processor};
use sampler::{PARAMETER_COUNT, number};
#[cfg(doc)]
use sampler_bank::SamplerRig;
use sampler_bank::{Playback, SamplerBank};
use sampler_dsp::engine::voice::Voice;
use time::Block;

/// MIDI channels a bank routes.
const CHANNELS: usize = 16;

/// How many banks may be on their way at once (sent, or back and not yet
/// freed).
const IN_FLIGHT: usize = 4;

/// How many finished voices each instrument keeps between blocks: as many
/// as its voice pool holds, so all of them may end in one block. A voice is
/// about 10 KB.
const KEPT: usize = 224;

/// How many finished voices may be on their way back to be freed. Past it
/// (the control side not collecting), a voice is freed where it ends, on
/// the audio thread, as it was before.
const FINISHED: usize = 256;
/// How long a replaced bank takes to fade out, frames: its ringing drums
/// neither click nor sound on under the new one's.
const FADE: usize = 4096;

/// Every parameter's plain value, in the contract's order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values(pub [f64; PARAMETER_COUNT]);

impl Default for Values {
    /// Every parameter at its default: the library as it ships.
    fn default() -> Values {
        let mut values = [0.0; PARAMETER_COUNT];
        for (value, parameter) in values.iter_mut().zip(sampler::parameters()) {
            *value = parameter.default;
        }
        Values(values)
    }
}

impl Values {
    /// Parameter `id`'s value.
    ///
    /// # Panics
    ///
    /// For an id the contract doesn't have: a bug here, not an input.
    #[must_use]
    pub fn get(&self, id: &str) -> f64 {
        self.0[sampler::position(id).expect("a sampler parameter")]
    }
}

/// What `values` have the bank play: the parameters, as `sampler-bank` takes them.
#[must_use]
pub fn playback(values: &Values) -> Playback {
    let at = |number: u32| values.0[number as usize];
    let set = at(number::ENVELOPE).round() >= 1.0;
    Playback {
        gain_db: at(number::GAIN) as f32,
        pan: at(number::PAN) as f32,
        tune_semitones: at(number::TUNE) as f32,
        tune_cents: (at(number::FINE_TUNE) * 100.0) as f32,
        envelope: set.then(|| (at(number::ATTACK).round() as u32, at(number::RELEASE).round() as u32)),
    }
}

/// Why a parameter wasn't set.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SamplerError {
    #[error("the sampler has no parameter {id:?}")]
    NoSuchParameter { id: ParameterId },
}

/// A bank and, per MIDI channel, the instrument it plays: resolved on the
/// control side, so the real-time side never clones an id.
pub struct Loaded {
    bank: SamplerBank,
    routes: [Option<String>; CHANNELS],
}

impl Loaded {
    fn new(mut bank: SamplerBank) -> Loaded {
        bank.keep_finished_voices(KEPT);
        let routes = core::array::from_fn(|channel| bank.channel_instrument(channel as u8).map(str::to_owned));
        Loaded { bank, routes }
    }

    /// Render frames `from..to` of the block into `out`, through `scratch`
    /// (interleaved stereo, as the bank renders). `left`: the frames of its
    /// fade still to play, for a bank that's leaving.
    fn render(&mut self, scratch: &mut [f32], outputs: &mut Outputs<'_>, (from, to): (usize, usize), left: Option<usize>) {
        let Some(scratch) = scratch.get_mut(..(to - from) * 2) else {
            return;
        };
        scratch.fill(0.0);
        self.bank.render(scratch);
        let mut add = |pair, gain: f32, data: &[f32]| {
            let Some(out) = outputs.get_mut::<Audio>(pair) else { return };
            for side in 0..out.channels().min(2) {
                let Some(channel) = out.channel_mut(side).get_mut(from..to) else {
                    continue;
                };
                let frames = channel.iter_mut().zip(data.as_chunks::<2>().0);
                match left {
                    None => frames.for_each(|(sample, frame)| *sample += frame[side] * gain),
                    Some(left) => frames.enumerate().for_each(|(at, (sample, frame))| {
                        *sample += frame[side] * gain * (left.saturating_sub(at) as f32 / FADE as f32);
                    }),
                }
            }
        };
        add(0, 1.0, scratch);
        self.bank.for_each_return(add);
    }

    /// One MIDI message, to the instrument its channel routes to.
    fn message(&mut self, bytes: [u8; 3], turn: Option<Turn>) {
        let Some(id) = self.routes[usize::from(bytes[0] & 0x0f)].as_deref() else {
            return;
        };
        self.bank.midi_message_for(id, bytes, turn);
    }
}

/// The controllers and the pitch wheel, by channel, where they were last put:
/// what a bank handed in later is told.
struct Moved {
    controllers: [[u8; 120]; 16],
    /// `(lsb, msb)`.
    wheels: [Option<(u8, u8)>; 16],
}

impl Default for Moved {
    fn default() -> Self {
        Self {
            controllers: [[sampler_bank::UNMOVED; 120]; 16],
            wheels: [None; 16],
        }
    }
}

impl Moved {
    fn hear(&mut self, [status, data1, data2]: [u8; 3]) {
        let channel = usize::from(status & 0x0f);
        match status & 0xf0 {
            0xb0 if data1 == sampler_bank::RESET_ALL_CONTROLLERS => {
                self.wheels[channel] = None;
                sampler_bank::reset(&mut self.controllers[channel]);
            }
            0xb0 => {
                if let Some(at) = self.controllers[channel].get_mut(usize::from(data1)) {
                    *at = data2 & 0x7f;
                }
            }
            0xe0 => self.wheels[channel] = Some((data1, data2)),
            _ => {}
        }
    }

    /// Told to `loaded`, in order.
    fn tell(&self, loaded: &mut Loaded) {
        for (channel, controllers) in (0u8..).zip(&self.controllers) {
            if let Some(id) = loaded.routes[usize::from(channel)].as_deref() {
                for (controller, value) in sampler_bank::told(controllers) {
                    loaded.bank.told_cc(id, controller, value);
                }
            }
            if let Some((lsb, msb)) = self.wheels[usize::from(channel)] {
                loaded.message([0xe0 | channel, lsb, msb], None);
            }
        }
    }
}

/// The sampler: one bank, played from MIDI.
#[architect::processor(name = "sampler")]
pub struct Sampler {
    /// Its parameters: set on the control side, taken at a block's start.
    #[value]
    #[init(Values::default())]
    values: Values,
    /// What the control side has set, and the contract's parameters.
    #[control]
    held: (Values, Vec<Parameter>),
    /// Banks to play from the next block on, in order.
    #[command(capacity = 4)]
    banks: Box<Loaded>,
    /// True for an export copy only. Live banks never wait on disk.
    #[init(false)]
    offline: bool,
    #[init(None)]
    ahead: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// The bank being played.
    #[init(None)]
    playing: Option<Box<Loaded>>,
    /// The bank it replaced, and the frames of its fade still to play.
    #[init(None)]
    leaving: Option<(Box<Loaded>, usize)>,
    /// Where the pedals and wheels are, for a bank that comes in later.
    #[init(Moved::default())]
    moved: Moved,
    /// Replaced banks, back to the control side to be freed.
    returns: GiveBack<Option<Box<Loaded>>>,
    /// The control side's end of `returns`.
    #[control]
    collector: Collector<Option<Box<Loaded>>>,
    /// Voices that ended, back to the control side to be freed.
    voices_back: GiveBack<Voice>,
    /// The control side's end of `voices_back`.
    #[control]
    voice_collector: Collector<Voice>,
    /// Interleaved stereo for the longest block, made on the control side.
    scratch: Vec<f32>,
    /// How many banks have been swapped in.
    #[measure]
    pub swaps: u64,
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

impl Sampler {
    /// A sampler for blocks of up to `max_frames`, playing nothing until it
    /// is handed a bank.
    #[must_use]
    #[allow(clippy::new_ret_no_self, reason = "a processor's pair, as the assemblies make every engine's")]
    pub fn new(max_frames: u32) -> (SamplerController, SamplerProcessor) {
        let (collector, returns) = rt::give_back(IN_FLIGHT);
        let (voice_collector, voices_back) = rt::give_back(FINISHED);
        Sampler::pair(
            (Values::default(), sampler::parameters()),
            returns,
            collector,
            voices_back,
            voice_collector,
            vec![0.0; max_frames as usize * 2],
        )
    }
}

impl SamplerProcessor {
    /// The control side publishes arming and monitoring changes here.
    pub fn follow_partition(&mut self, ahead: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>) {
        self.ahead = ahead;
    }

    /// Called when constructing an offline graph, before any bank arrives.
    pub fn set_offline(&mut self, offline: bool) {
        self.offline = offline;
    }
}

impl Processor for SamplerProcessor {
    fn name(&self) -> &'static str {
        "sampler"
    }

    fn ports(&self) -> &[Port] {
        PORTS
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

impl SamplerProcessor {
    fn play_block(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let _reads = self.offline.then(sampler_bank::offline_reads);
        let mut swaps = 0;
        while let Some(bank) = self.banks.pop() {
            // One comes back for each that came in, sooner or later.
            match self.playing.replace(bank) {
                Some(replaced) => {
                    if let Some((gone, _)) = self.leaving.replace((replaced, FADE)) {
                        self.returns.give(Some(gone));
                    }
                }
                None => self.returns.give(None),
            }
            swaps += 1;
        }
        if swaps > 0 {
            self.swaps.set(self.swaps.get() + swaps);
        }
        if (self.values.updated() || swaps > 0)
            && let Some(loaded) = self.playing.as_deref_mut()
        {
            loaded.bank.set_playback(&playback(self.values.read()));
            if swaps > 0 {
                self.moved.tell(loaded);
            }
        }
        let Some(midi) = inputs.get::<Midi>(0) else {
            return;
        };
        for event in midi.iter() {
            self.moved.hear(event.bytes);
        }
        let frames = (block.frames as usize).min(self.scratch.len() / 2);
        if let Some((mut bank, left)) = self.leaving.take() {
            bank.render(&mut self.scratch, outputs, (0, frames), Some(left));
            let voices_back = &mut self.voices_back;
            bank.bank.take_finished_voices(|voice| voices_back.give(voice));
            match left.saturating_sub(frames) {
                0 => self.returns.give(Some(bank)),
                left => self.leaving = Some((bank, left)),
            }
        }
        let Some(loaded) = self.playing.as_deref_mut() else { return };
        let mut at = 0;
        for event in midi.iter() {
            let offset = (event.offset as usize).min(frames);
            if offset > at {
                loaded.render(&mut self.scratch, outputs, (at, offset), None);
                at = offset;
            }
            loaded.message(event.bytes, event.turn);
        }
        if at < frames {
            loaded.render(&mut self.scratch, outputs, (at, frames), None);
        }
        let voices_back = &mut self.voices_back;
        loaded.bank.take_finished_voices(|voice| voices_back.give(voice));
    }
}

impl SamplerController {
    /// Set parameter `id` to `value` (normalized), heard from the next block.
    ///
    /// # Errors
    ///
    /// [`SamplerError::NoSuchParameter`] for an id the contract doesn't have.
    pub fn set(&self, id: &ParameterId, value: Normalized) -> Result<(), SamplerError> {
        let mut held = self.held.lock();
        let at = held
            .1
            .iter()
            .position(|p| p.id == *id)
            .ok_or_else(|| SamplerError::NoSuchParameter { id: id.clone() })?;
        held.0.0[at] = held.1[at].plain(value);
        self.set_values(held.0);
        Ok(())
    }

    /// Set parameter number `index` (its place in the contract's list: an
    /// effect slot's numbering).
    ///
    /// # Errors
    ///
    /// As [`set`](Self::set).
    pub fn set_index(&self, index: u32, value: Normalized) -> Result<(), SamplerError> {
        let id = self.held.lock().1.get(index as usize).map(|p| p.id.clone());
        self.set(
            &id.ok_or(SamplerError::NoSuchParameter {
                id: ParameterId::Number(index),
            })?,
            value,
        )
    }

    /// Set exactly `values` (number, normalized), every other parameter at
    /// its default: what a slot's list of values means, so a value taken
    /// off the slot goes back to the contract's default. Numbers it doesn't
    /// have are ignored, as a plug-in ignores a parameter it doesn't have.
    pub fn set_all(&self, values: impl IntoIterator<Item = (u32, Normalized)>) {
        let mut held = self.held.lock();
        let mut all = Values::default();
        for (index, value) in values {
            if let Some(parameter) = held.1.get(index as usize) {
                all.0[index as usize] = parameter.plain(value);
            }
        }
        held.0 = all;
        self.set_values(all);
    }

    /// The parameters as last set.
    #[must_use]
    pub fn values(&self) -> Values {
        self.held.lock().0
    }

    /// Play `bank` from the next block on. The bank it replaces comes back
    /// here and is freed by a later call (or [`collect`](Self::collect)).
    ///
    /// # Errors
    ///
    /// [`Busy`] when [`IN_FLIGHT`] banks haven't come back yet: the
    /// real-time side hasn't run since; try again after its next block.
    pub fn play(&self, bank: SamplerBank) -> Result<(), Busy> {
        self.offer(&mut Some(bank))
    }

    /// [`play`](Self::play), which takes `bank` only when there's room: one
    /// that took long to load is kept for another try.
    ///
    /// # Errors
    ///
    /// As [`play`](Self::play).
    pub fn offer(&self, bank: &mut Option<SamplerBank>) -> Result<(), Busy> {
        let mut collector = self.collector.lock();
        collector.reserve()?;
        if let Some(bank) = bank.take() {
            // `reserve` keeps the banks in flight within the queue's
            // capacity, so the send has room.
            let _ = self.send_banks(Box::new(Loaded::new(bank)));
        }
        Ok(())
    }

    /// Free the banks and the voices that have come back. Returns how many.
    /// Call it on a timer too: a voice that ended is freed here.
    pub fn collect(&self) -> usize {
        self.collector.lock().collect() + self.voice_collector.lock().collect()
    }
}

#[cfg(test)]
mod tests;
