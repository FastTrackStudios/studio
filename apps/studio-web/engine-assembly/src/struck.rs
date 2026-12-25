//! Notes heard for a moment on a track's instrument (a note just written, a
//! chord pressed): what a keyboard would play into it, on the tracks that
//! listen to one. While the song plays, nothing is.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use midi::{Midi, MidiEvent};
use processor::{Events, Inputs, Outputs, Port, Processor};
use time::Block;
use transport::{Follow, Timeline};

/// The most notes struck together: a bass and a voicing of seven.
const NOTES: usize = 8;
/// How long they are held, seconds.
const HELD_FOR: f64 = 0.5;
/// How hard they are struck: a chord's loudness with no dynamic written.
pub const VELOCITY: u8 = 80;

/// What is asked for: the latest only, so no two asked at once pile up. A
/// byte a note (its pitch, the top bit set), 0 for none.
#[derive(Default)]
pub struct Strikes {
    notes: AtomicU64,
    /// How many were asked: each track that listens plays each once.
    asked: AtomicU64,
}

impl Strikes {
    /// `pitches` (the first eight) struck at the next block, in place of what
    /// was struck last.
    pub fn strike(&self, pitches: &[u8]) {
        let mut notes = [0; NOTES];
        for (note, pitch) in notes.iter_mut().zip(pitches.iter().filter(|pitch| **pitch < 128)) {
            *note = pitch | 0x80;
        }
        if notes != [0; NOTES] {
            self.notes.store(u64::from_le_bytes(notes), Ordering::Release);
            self.asked.fetch_add(1, Ordering::AcqRel);
        }
    }
}

const PORTS: &[Port] = &[Port::input::<Timeline>("timeline"), Port::output::<Midi>("out")];

/// A listening track's keyboard: its processor.
pub struct Keyboard {
    strikes: Arc<Strikes>,
    /// The strike it played last.
    played: u64,
    held: [u8; NOTES],
    /// How many frames more they're held.
    left: u32,
    follow: Follow,
}

impl Keyboard {
    pub fn new(strikes: Arc<Strikes>) -> Keyboard {
        Keyboard {
            played: strikes.asked.load(Ordering::Acquire),
            strikes,
            held: [0; NOTES],
            left: 0,
            follow: Follow::default(),
        }
    }

    fn let_go(&mut self, offset: u32, out: &mut Events<MidiEvent>) {
        for note in std::mem::take(&mut self.held).into_iter().filter(|note| *note != 0) {
            out.push(MidiEvent::note_off(offset, 0, note & 0x7f));
        }
    }
}

impl Processor for Keyboard {
    fn name(&self) -> &'static str {
        "keyboard"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let mut playing = false;
        if let Some(timeline) = inputs.get::<Timeline>(0) {
            self.follow.block(timeline, block.frames, |run| playing |= run.playing);
        }
        let Some(out) = outputs.get_mut::<Midi>(0) else { return };
        let asked = self.strikes.asked.load(Ordering::Acquire);
        let again = asked != self.played && !playing;
        self.played = asked;
        if playing || again {
            self.let_go(0, out);
        } else if self.left < block.frames {
            self.let_go(self.left, out);
        }
        self.left = self.left.saturating_sub(block.frames);
        if again {
            self.held = self.strikes.notes.load(Ordering::Acquire).to_le_bytes();
            self.left = (HELD_FOR * f64::from(block.rate.hz())) as u32;
            for note in self.held.into_iter().filter(|note| *note != 0) {
                out.push(MidiEvent::note_on(0, 0, note & 0x7f, VELOCITY));
            }
        }
    }
}
