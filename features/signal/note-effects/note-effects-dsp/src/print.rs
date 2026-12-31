//! A chain of MIDI effects run over written notes: what it plays, as notes.

use midi::{Midi, MidiEvent, Turn};
use processor::{Events, Format, Media};

use crate::{Core, Span};

/// Frames printed at a time. The notes are the same whatever it is.
const BLOCK: u32 = 512;

/// A note on the song's frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Note {
    pub start: u64,
    pub end: u64,
    pub channel: u8,
    pub key: u8,
    pub velocity: u8,
    pub turn: Option<Turn>,
}

/// What `chain` plays for `notes` (in the order they start), from frame
/// `from` to frame `to`, in the order they start. Echoes and strums begun
/// by then play out, for up to `tail` frames more; what is still sounding
/// after that, or held by a latch at `to`, ends there.
///
/// `spans` gives a block's spans of the song, as the transport would
/// (frame, frames, where to put them). The transport plays from `from`.
pub fn print(
    chain: &mut [Core],
    notes: &[Note],
    (from, to, tail): (u64, u64, u64),
    mut spans: impl FnMut(u64, u32, &mut Vec<Span>),
) -> Vec<Note> {
    // Every start and end: an end before a start on the same frame.
    let mut events: Vec<(u64, bool, MidiEvent)> = Vec::with_capacity(notes.len() * 2);
    for note in notes.iter().filter(|note| (from..to).contains(&note.start)) {
        let mut on = MidiEvent::note_on(0, note.channel, note.key, note.velocity.max(1));
        on.turn = note.turn;
        events.push((note.start, true, on));
        let end = note.end.min(to).max(note.start + 1);
        events.push((end, false, MidiEvent::note_off(0, note.channel, note.key)));
    }
    events.sort_by_key(|(at, starts, _)| (*at, *starts));
    let format = Format {
        max_frames: BLOCK,
        channels: 0,
        events: 8192,
    };
    let (mut input, mut output) = (Midi::buffer(&format), Midi::buffer(&format));
    let mut within = Vec::new();
    let mut printed = Printed::default();
    let mut left = events.as_slice();
    let mut at = from;
    let last = to.saturating_add(tail);
    while at < last {
        // A block ends where the item does: a latch lets go there.
        let end = if at < to { to } else { last };
        let frames = (end - at).min(u64::from(BLOCK)) as u32;
        if at == to {
            chain.iter_mut().for_each(Core::let_go);
        }
        if at >= to && left.is_empty() && chain.iter().all(Core::is_quiet) {
            break;
        }
        within.clear();
        spans(at, frames, &mut within);
        Midi::clear(&mut input, frames);
        while let Some(((when, _, event), rest)) = left.split_first()
            && *when < at + u64::from(frames)
        {
            input.push(MidiEvent {
                offset: (when - at) as u32,
                ..*event
            });
            left = rest;
        }
        for core in chain.iter_mut() {
            Midi::clear(&mut output, frames);
            core.process(&input, &within, frames, &mut output);
            core::mem::swap(&mut input, &mut output);
        }
        printed.take(at, &input);
        at += u64::from(frames);
    }
    printed.finish(at)
}

/// Starts and ends put together into notes.
#[derive(Default)]
struct Printed {
    notes: Vec<Note>,
    /// Those still to end, by their place in `notes`.
    open: Vec<usize>,
}

impl Printed {
    fn take(&mut self, block: u64, events: &Events<MidiEvent>) {
        for event in events.iter() {
            let at = block + u64::from(event.offset);
            let [status, key, _] = event.bytes;
            let channel = status & 0x0f;
            if let Some((key, velocity)) = event.started_note() {
                self.open.push(self.notes.len());
                self.notes.push(Note {
                    start: at,
                    end: at,
                    channel,
                    key,
                    velocity,
                    turn: event.turn,
                });
            } else if matches!(status & 0xf0, 0x80 | 0x90)
                && let Some(n) = self
                    .open
                    .iter()
                    .position(|n| (self.notes[*n].channel, self.notes[*n].key) == (channel, key))
            {
                let note = self.open.remove(n);
                self.notes[note].end = at;
            }
        }
    }

    fn finish(mut self, at: u64) -> Vec<Note> {
        for n in self.open.drain(..) {
            self.notes[n].end = at;
        }
        self.notes.retain(|note| note.end > note.start);
        self.notes
    }
}
