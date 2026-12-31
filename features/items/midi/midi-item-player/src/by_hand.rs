//! Notes heard by hand while an item is edited, beside the song's: asked for
//! as the whole of what's to sound, so what's left out ends. Every one ends
//! after its time as well, whatever became of whoever asked.

use midi::MidiEvent;

use crate::Sounding;

/// As many as sound at once.
pub(crate) const MOST: usize = 64;

/// One note struck: pitch, velocity and channel, and which strike it is (0:
/// none), so the same key pressed again starts again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Struck {
    note: [u8; 3],
    strike: u64,
}

/// All that's to sound, and for how long.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Asked {
    notes: [Struck; MOST],
    frames: u64,
    strikes: u64,
}

impl Default for Asked {
    fn default() -> Asked {
        Asked {
            notes: [Struck::default(); MOST],
            frames: 0,
            strikes: 0,
        }
    }
}

impl Asked {
    /// `notes` and no others for `frames` (see [`item::ItemPlayer::hear`]): one
    /// sounding already carries on, unless each is struck `afresh`.
    pub(crate) fn hear(&mut self, notes: &[[u8; 3]], frames: u64, afresh: bool) {
        let before = self.notes;
        self.notes = [Struck::default(); MOST];
        for (slot, note) in self.notes.iter_mut().zip(notes) {
            let going = before.iter().find(|struck| struck.strike > 0 && struck.note == *note && !afresh);
            *slot = match going {
                Some(struck) => *struck,
                None => {
                    self.strikes += 1;
                    Struck {
                        note: *note,
                        strike: self.strikes,
                    }
                }
            };
        }
        self.frames = frames;
    }
}

/// The processor's side: what sounds by hand.
#[derive(Debug, Default)]
pub(crate) struct ByHand {
    wanted: Asked,
    sounding: Asked,
}

fn holds(asked: &Asked, strike: u64) -> bool {
    asked.notes.iter().any(|struck| struck.strike == strike)
}

impl ByHand {
    /// Real-time safe.
    pub(crate) fn ask(&mut self, asked: &Asked) {
        self.wanted = *asked;
    }

    /// End what's no longer asked for and start what's new, on the block's
    /// first frame; what finds no room in `out` goes in the next. A key the
    /// song sounds too (`song`) is left to its own note-off. Real-time safe.
    pub(crate) fn block(&mut self, frames: u32, out: &mut processor::Events<MidiEvent>, song: impl Fn(u8, u8) -> bool) {
        for slot in &mut self.sounding.notes {
            let [pitch, _, channel] = slot.note;
            let over = slot.strike > 0 && !holds(&self.wanted, slot.strike);
            if over && (song(channel, pitch) || out.push(MidiEvent::note_off(0, channel, pitch))) {
                *slot = Struck::default();
            }
        }
        for struck in &self.wanted.notes {
            if struck.strike == 0 || holds(&self.sounding, struck.strike) {
                continue;
            }
            let [pitch, velocity, channel] = struck.note;
            if let Some(slot) = self.sounding.notes.iter_mut().find(|slot| slot.strike == 0)
                && out.push(MidiEvent::note_on(0, channel, pitch, velocity))
            {
                *slot = *struck;
            }
        }
        self.wanted.frames = self.wanted.frames.saturating_sub(u64::from(frames));
        if self.wanted.frames == 0 {
            self.wanted.notes = [Struck::default(); MOST];
        }
    }

    pub(crate) fn sounding(&self) -> Sounding {
        let mut on = Sounding::default();
        for struck in self.sounding.notes.iter().filter(|struck| struck.strike > 0) {
            on.note_on(struck.note[2], struck.note[0]);
        }
        on
    }
}
