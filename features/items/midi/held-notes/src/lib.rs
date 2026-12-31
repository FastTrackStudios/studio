//! What a MIDI source (a track's MIDI items, a keyboard played live) has
//! sounding: notes down, pedals and wheels held.
//!
//! - [`Held`]: that, as values, and what ends it.
//! - [`channels::Channels`]: the patch, controllers and wheels each channel is on.
//! - [`Shared`]: a source's, readable once the source has run its last block.
//! - [`LetGo`]: a node put where a source was as it leaves the graph (its
//!   song left, its track disarmed): on its first block it ends what the
//!   source left sounding, which nobody else would.
//!
//! Everything on the audio thread is real-time safe.

pub mod channels;

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering},
};

use midi::{Midi, MidiEvent};
use processor::{Events, Inputs, Outputs, Port, Processor};
use time::Block;

/// What a source holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Held {
    /// Notes: a bit per channel and pitch.
    pub notes: [u128; 16],
    /// Channels whose [`LEANED_ON`] controllers and bend are off their rest.
    pub leaned: [u16; LEANED_ON.len()],
    pub bent: u16,
}

/// Controllers a hand or foot holds, which spring back to 0: the
/// modulation wheel, the sustain and sostenuto pedals.
pub const LEANED_ON: [u8; 3] = [1, 64, 66];

impl Held {
    /// `event` was let through.
    pub fn heard(&mut self, event: &MidiEvent) {
        let [status, first, second] = event.bytes;
        let (channel, on) = (usize::from(status & 0x0f), 1u16 << (status & 0x0f));
        let set = |bits: &mut u16, held: bool| if held { *bits |= on } else { *bits &= !on };
        let bit = 1u128 << (first & 0x7f);
        match status & 0xf0 {
            0x90 if second > 0 => self.notes[channel] |= bit,
            0x80 | 0x90 => self.notes[channel] &= !bit,
            // All sound off, all notes off.
            0xb0 if first == 120 || first == 123 => self.notes[channel] = 0,
            // Every controller reset.
            0xb0 if first == 121 => {
                self.leaned.iter_mut().for_each(|channels| *channels &= !on);
                self.bent &= !on;
            }
            0xb0 => {
                if let Some(at) = LEANED_ON.iter().position(|controller| *controller == first) {
                    set(&mut self.leaned[at], second > 0);
                }
            }
            0xe0 => set(&mut self.bent, (first, second) != (0, 0x40)),
            _ => {}
        }
    }

    /// End it from `offset`; what doesn't fit in `out` stays held. Whether
    /// it all fitted.
    pub fn end(&mut self, offset: u32, out: &mut Events<MidiEvent>) -> bool {
        self.let_go(offset, |event| out.push(event))
    }

    /// End it from `offset`; what `each` doesn't take (false) stays held.
    /// Whether it took it all.
    pub fn let_go(&mut self, offset: u32, mut each: impl FnMut(MidiEvent) -> bool) -> bool {
        for (channel, notes) in self.notes.iter_mut().enumerate() {
            while *notes != 0 {
                if !each(MidiEvent::note_off(offset, channel as u8, notes.trailing_zeros() as u8)) {
                    return false;
                }
                *notes &= *notes - 1;
            }
        }
        for (controller, channels) in LEANED_ON.iter().zip(&mut self.leaned) {
            while *channels != 0 {
                let bytes = [0xb0 | channels.trailing_zeros() as u8, *controller, 0];
                if !each(MidiEvent { offset, bytes, turn: None }) {
                    return false;
                }
                *channels &= *channels - 1;
            }
        }
        while self.bent != 0 {
            let bytes = [0xe0 | self.bent.trailing_zeros() as u8, 0, 0x40];
            if !each(MidiEvent { offset, bytes, turn: None }) {
                return false;
            }
            self.bent &= self.bent - 1;
        }
        true
    }
}

/// What a source holds, as its last block left it.
#[derive(Debug, Default)]
pub struct Shared {
    notes: [[AtomicU64; 2]; 16],
    leaned: [AtomicU16; LEANED_ON.len()],
    bent: AtomicU16,
}

impl Shared {
    /// The source's, after a block that changed it.
    pub fn store(&self, held: &Held) {
        for (to, notes) in self.notes.iter().zip(held.notes) {
            to[0].store(notes as u64, Ordering::Relaxed);
            to[1].store((notes >> 64) as u64, Ordering::Relaxed);
        }
        for (to, channels) in self.leaned.iter().zip(held.leaned) {
            to.store(channels, Ordering::Relaxed);
        }
        self.bent.store(held.bent, Ordering::Release);
    }

    fn load(&self) -> Held {
        let bent = self.bent.load(Ordering::Acquire);
        let mut held = Held { bent, ..Held::default() };
        for (notes, from) in held.notes.iter_mut().zip(&self.notes) {
            *notes = u128::from(from[0].load(Ordering::Relaxed)) | u128::from(from[1].load(Ordering::Relaxed)) << 64;
        }
        for (channels, from) in held.leaned.iter_mut().zip(&self.leaned) {
            *channels = from.load(Ordering::Relaxed);
        }
        held
    }
}

/// Ends what a source that has left the graph left sounding. Connected
/// where that was, in the change that takes it away.
pub struct LetGo {
    of: Arc<Shared>,
    left: Option<Held>,
    done: Arc<AtomicBool>,
}

impl LetGo {
    /// For the source of `of`; and whether it's done, to be taken away.
    #[must_use]
    pub fn new(of: Arc<Shared>) -> (LetGo, Arc<AtomicBool>) {
        let done = Arc::new(AtomicBool::new(false));
        let node = LetGo {
            of,
            left: None,
            done: done.clone(),
        };
        (node, done)
    }
}

const PORTS: &[Port] = &[Port::output::<Midi>("out")];

impl Processor for LetGo {
    fn name(&self) -> &'static str {
        "notes let go"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, _: &Block, _: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let Some(out) = outputs.get_mut::<Midi>(0) else { return };
        let of = &self.of;
        if self.left.get_or_insert_with(|| of.load()).end(0, out) {
            self.done.store(true, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests;
