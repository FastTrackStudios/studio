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
//! sent for. It never loads, frees, locks or waits, and allocates nothing
//! while voices sound and release or banks are swapped, **except when a note
//! starts**: `sampler-dsp`'s note-on allocates (its envelopes and articulation
//! strings, about 30 times a note; `tests/no_alloc.rs`), which is voice-engine
//! work still to do.
//!
//! This is the job today's `SamplerRig` did on the old engine through a
//! `BankInstrument` that locked the bank on the audio thread and applied a
//! block's MIDI at its start.
//!
//! Ports: `midi` in ([`Midi`]), `out` ([`Audio`], the bank's stereo mix: the
//! left channel on channel 0, the right on channel 1). Latency: none (the
//! bank plays live; document mode's look-ahead is its offline render).

use architect::rt::{self, Busy, Collector, GiveBack};
use audio::{Audio, AudioBuffer};
use midi::Midi;
use processor::{Inputs, Outputs, Port, Processor};
use sampler_bank::SamplerBank;
#[cfg(doc)]
use sampler_bank::SamplerRig;
use time::Block;

/// MIDI channels a bank routes.
const CHANNELS: usize = 16;

/// How many banks may be on their way at once (sent, or back and not yet
/// freed).
const IN_FLIGHT: usize = 4;

/// A bank and, per MIDI channel, the instrument it plays: resolved on the
/// control side, so the real-time side never clones an id.
pub struct Loaded {
    bank: SamplerBank,
    routes: [Option<String>; CHANNELS],
}

impl Loaded {
    fn new(bank: SamplerBank) -> Loaded {
        let routes = core::array::from_fn(|channel| bank.channel_instrument(channel as u8).map(str::to_owned));
        Loaded { bank, routes }
    }

    /// Render frames `from..to` of the block into `out`, through `scratch`
    /// (interleaved stereo, as the bank renders).
    fn render(&mut self, scratch: &mut [f32], out: &mut AudioBuffer, from: usize, to: usize) {
        let Some(scratch) = scratch.get_mut(..(to - from) * 2) else { return };
        scratch.fill(0.0);
        self.bank.render(scratch);
        for side in 0..out.channels().min(2) {
            let Some(channel) = out.channel_mut(side).get_mut(from..to) else { continue };
            for (sample, frame) in channel.iter_mut().zip(scratch.chunks_exact(2)) {
                *sample += frame[side];
            }
        }
    }

    /// One MIDI message, to the instrument its channel routes to.
    fn message(&mut self, [status, data1, data2]: [u8; 3]) {
        let Some(id) = self.routes[usize::from(status & 0x0f)].as_deref() else { return };
        self.bank.midi_message_for(id, status, data1, data2);
    }
}

/// The sampler: one bank, played from MIDI.
#[architect::processor(name = "sampler")]
pub struct Sampler {
    /// Banks to play from the next block on, in order.
    #[command(capacity = 4)]
    banks: Box<Loaded>,
    /// The bank being played.
    #[init(None)]
    playing: Option<Box<Loaded>>,
    /// Replaced banks, back to the control side to be freed.
    returns: GiveBack<Option<Box<Loaded>>>,
    /// The control side's end of `returns`.
    #[control]
    collector: Collector<Option<Box<Loaded>>>,
    /// Interleaved stereo for the longest block, made on the control side.
    scratch: Vec<f32>,
    /// How many banks have been swapped in.
    #[measure]
    pub swaps: u64,
}

const PORTS: &[Port] = &[Port::input::<Midi>("midi"), Port::output::<Audio>("out")];

impl Sampler {
    /// A sampler for blocks of up to `max_frames`, playing nothing until it
    /// is handed a bank.
    #[must_use]
    pub fn new(max_frames: u32) -> (SamplerController, SamplerProcessor) {
        let (collector, returns) = rt::give_back(IN_FLIGHT);
        Sampler::pair(returns, collector, vec![0.0; max_frames as usize * 2])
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
        let mut swaps = 0;
        while let Some(bank) = self.banks.pop() {
            let replaced = self.playing.replace(bank);
            self.returns.give(replaced);
            swaps += 1;
        }
        if swaps > 0 {
            self.swaps.set(self.swaps.get() + swaps);
        }
        let (Some(midi), Some(out)) = (inputs.get::<Midi>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let Some(loaded) = self.playing.as_deref_mut() else { return };
        let frames = (block.frames as usize).min(self.scratch.len() / 2);
        let mut at = 0;
        for event in midi.iter() {
            let offset = (event.offset as usize).min(frames);
            if offset > at {
                loaded.render(&mut self.scratch, out, at, offset);
                at = offset;
            }
            loaded.message(event.bytes);
        }
        if at < frames {
            loaded.render(&mut self.scratch, out, at, frames);
        }
    }
}

impl SamplerController {
    /// Play `bank` from the next block on. The bank it replaces comes back
    /// here and is freed by a later call (or [`collect`](Self::collect)).
    ///
    /// # Errors
    ///
    /// [`Busy`] when [`IN_FLIGHT`] banks haven't come back yet: the
    /// real-time side hasn't run since; try again after its next block.
    pub fn play(&self, bank: SamplerBank) -> Result<(), Busy> {
        let loaded = Box::new(Loaded::new(bank));
        let mut collector = self.collector.lock();
        collector.reserve()?;
        // `reserve` keeps the banks in flight within the queue's capacity,
        // so the send has room.
        let _ = self.send_banks(loaded);
        Ok(())
    }

    /// Free the banks that have come back. Returns how many.
    pub fn collect(&self) -> usize {
        self.collector.lock().collect()
    }
}
