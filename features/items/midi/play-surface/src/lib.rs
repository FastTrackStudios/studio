//! A surface to play notes from: piano keys, chord pads and drum pads,
//! under fingers or the computer's own keys. Which note is where, and what
//! goes to the instrument as each is pressed and let go; nothing here draws
//! or sends.
//!
//! - [`Surface`]: how it's set (what's shown, octave, velocity, sustain…)
//!   and what is held. Everything pressed is held by a [`Holder`] (a
//!   finger, a key), and answers the [`Message`]s that make it so. A note
//!   two holders have sounds once and ends with the last of them.
//! - [`keys`]: the piano's keys, where each is drawn and which is under a
//!   finger.
//! - [`chords`]: the chord pads and a chord's notes.
//! - [`pads`]: a kit's named notes as pads, sixteen to a bank.
//! - [`typed`]: what the computer's keys play.
#![forbid(unsafe_code)]

pub mod chords;
pub mod keys;
pub mod pads;
#[cfg(test)]
mod tests;
pub mod typed;

use std::collections::BTreeMap;

use chords::{Added, Chord};
use pads::Pad;
use typed::Typed;

/// The sustain pedal and the modulation wheel, as controllers.
pub const SUSTAIN: u8 = 64;
pub const MODULATION: u8 = 1;
/// A bend all the way up, and down.
pub const BEND: i16 = 8191;
/// How hard a press plays unless it's set.
pub const VELOCITY: u8 = 90;
/// The lowest C the keys are drawn from, unless moved: C3.
pub const LOW: u8 = 48;

/// Something for the instrument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Message {
    Note { note: u8, velocity: u8, on: bool },
    Control { controller: u8, value: u8 },
    Bend(i16),
}

/// What is shown to play.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Shown {
    /// The pads for a kit's track, the keys for any other.
    #[default]
    Auto,
    Keys,
    Chords,
    Pads,
}

/// Who holds what they pressed.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Holder {
    /// A finger, or the mouse.
    Finger(i32),
    /// A key of the computer's.
    Key(String),
}

/// The surface: how it's set, and what is held.
#[derive(Debug, Clone, PartialEq)]
pub struct Surface {
    /// What was chosen; what's drawn is [`shows`](Self::shows).
    pub shown: Shown,
    /// The track played is a kit.
    pub kit: bool,
    /// The lowest C drawn.
    pub low: u8,
    pub velocity: u8,
    pub modulation: u8,
    pub sustain: bool,
    /// 0 is the middle; springs back as it's let go.
    pub bend: i16,
    pub added: Added,
    pub bank: usize,
    pub pads: Vec<Pad>,
    /// The computer's keys play.
    pub typing: bool,
    /// The next key is the window's all the same.
    pub passes: bool,
    held: BTreeMap<Holder, Vec<u8>>,
    /// The keys that are down for something other than a note.
    down: BTreeMap<String, Typed>,
}

impl Default for Surface {
    fn default() -> Self {
        Surface {
            shown: Shown::Auto,
            kit: false,
            low: LOW,
            velocity: VELOCITY,
            modulation: 0,
            sustain: false,
            bend: 0,
            added: Added::default(),
            bank: 0,
            pads: Vec::new(),
            typing: true,
            passes: false,
            held: BTreeMap::new(),
            down: BTreeMap::new(),
        }
    }
}

impl Surface {
    /// What is drawn: never [`Shown::Auto`].
    #[must_use]
    pub fn shows(&self) -> Shown {
        match self.shown {
            Shown::Auto if self.kit => Shown::Pads,
            Shown::Auto => Shown::Keys,
            chosen => chosen,
        }
    }

    /// Whether `note` is held.
    #[must_use]
    pub fn sounds(&self, note: u8) -> bool {
        self.held.values().any(|notes| notes.contains(&note))
    }

    /// Whether somebody holds just `notes`: a chord's pad.
    #[must_use]
    pub fn plays(&self, notes: &[u8]) -> bool {
        self.held.values().any(|held| held == notes)
    }

    /// `holder` plays `notes`, in place of what it held.
    pub fn press(&mut self, holder: Holder, notes: Vec<u8>) -> Vec<Message> {
        if self.held.get(&holder) == Some(&notes) {
            return Vec::new();
        }
        let mut out = self.release(&holder);
        for note in &notes {
            // Struck again under another finger: it ends, then begins.
            if self.sounds(*note) {
                out.push(off(*note));
            }
            out.push(Message::Note {
                note: *note,
                velocity: self.velocity,
                on: true,
            });
        }
        self.held.insert(holder, notes);
        out
    }

    /// `holder` slid onto `note`: played if it holds something and `note` is another.
    pub fn slide(&mut self, holder: Holder, note: u8) -> Vec<Message> {
        if self.held.contains_key(&holder) {
            self.press(holder, vec![note])
        } else {
            Vec::new()
        }
    }

    /// `holder` lets go.
    pub fn release(&mut self, holder: &Holder) -> Vec<Message> {
        let notes = self.held.remove(holder).unwrap_or_default();
        notes.into_iter().filter(|note| !self.sounds(*note)).map(off).collect()
    }

    pub fn strike(&mut self, holder: Holder, pad: &Pad) -> Vec<Message> {
        let mut out: Vec<Message> = pad
            .controller
            .map(|(controller, value)| Message::Control { controller, value })
            .into_iter()
            .collect();
        out.extend(self.press(holder, vec![pad.note]));
        out
    }

    pub fn play_chord(&mut self, holder: Holder, chord: &Chord) -> Vec<Message> {
        self.press(holder, chord.notes.clone())
    }

    /// Everything let go: what is held, the pedal, the wheel and the bend.
    pub fn let_go(&mut self) -> Vec<Message> {
        let mut out: Vec<Message> = Vec::new();
        for holder in self.held.keys().cloned().collect::<Vec<_>>() {
            out.extend(self.release(&holder));
        }
        out.extend(self.set_sustain(false));
        out.extend(self.set_modulation(0));
        out.extend(self.set_bend(0));
        self.down.clear();
        self.passes = false;
        out
    }

    pub fn set_sustain(&mut self, on: bool) -> Option<Message> {
        let changed = std::mem::replace(&mut self.sustain, on) != on;
        changed.then_some(Message::Control {
            controller: SUSTAIN,
            value: if on { 127 } else { 0 },
        })
    }

    pub fn set_bend(&mut self, to: i16) -> Option<Message> {
        let to = to.clamp(-BEND, BEND);
        let changed = std::mem::replace(&mut self.bend, to) != to;
        changed.then_some(Message::Bend(to))
    }

    pub fn set_modulation(&mut self, value: u8) -> Option<Message> {
        let value = value.min(127);
        let changed = std::mem::replace(&mut self.modulation, value) != value;
        changed.then_some(Message::Control {
            controller: MODULATION,
            value,
        })
    }

    pub fn set_velocity(&mut self, velocity: u8) {
        self.velocity = velocity.clamp(1, 127);
    }

    /// The keys drawn `by` octaves higher.
    pub fn move_octave(&mut self, by: i8) {
        self.set_low(i16::from(self.low) + 12 * i16::from(by));
    }

    /// The keys drawn from the C at or under `low`.
    pub fn set_low(&mut self, low: i16) {
        let c = low.clamp(0, i16::from(keys::HIGHEST_LOW)) / 12 * 12;
        self.low = u8::try_from(c).unwrap_or(LOW);
    }

    /// The banks there are pads for.
    #[must_use]
    pub fn banks(&self) -> usize {
        self.pads.len().div_ceil(pads::BANK).max(1)
    }

    pub fn show_bank(&mut self, bank: usize) {
        self.bank = bank.min(self.banks() - 1);
    }

    /// The pads drawn.
    #[must_use]
    pub fn bank_pads(&self) -> &[Pad] {
        let bank = self.bank.min(self.banks() - 1);
        self.pads.chunks(pads::BANK).nth(bank).unwrap_or_default()
    }

    /// The pads of the track now played; another kit starts at its first bank.
    pub fn set_pads(&mut self, pads: Vec<Pad>) {
        if self.pads != pads {
            self.pads = pads;
            self.bank = 0;
        }
    }

    /// `key` of the computer's went down (`repeat`: is still down): what it
    /// plays; none when it isn't the surface's, and the window's to use.
    pub fn key_down(&mut self, key: &str, repeat: bool) -> Option<Vec<Message>> {
        if !self.typing {
            return None;
        }
        let typed = typed::typed(key, self.shows())?;
        if repeat {
            // Down since before the surface was here: the window's.
            return self.down.contains_key(key).then(Vec::new);
        }
        if self.passes {
            self.passes = false;
            return None;
        }
        // Down again without having come up: the window wasn't told (another
        // was in front by then).
        let mut out = self.key_up(key).unwrap_or_default();
        self.down.insert(key.to_owned(), typed);
        let holder = || Holder::Key(key.to_owned());
        out.extend(match typed {
            Typed::Note(up) => match self.low.checked_add(up).filter(|note| *note < 128) {
                Some(note) => self.press(holder(), vec![note]),
                None => Vec::new(),
            },
            Typed::Pad(at) => match self.bank_pads().get(at).cloned() {
                Some(pad) => self.strike(holder(), &pad),
                None => Vec::new(),
            },
            Typed::Octave(by) => {
                self.move_octave(by);
                Vec::new()
            }
            Typed::Velocity(by) => {
                self.set_velocity(self.velocity.saturating_add_signed(by));
                Vec::new()
            }
            Typed::Sustain => self.set_sustain(true).into_iter().collect(),
            Typed::Modulation(value) => self.set_modulation(value).into_iter().collect(),
            Typed::Bend(to) => self.set_bend(to).into_iter().collect(),
        });
        Some(out)
    }

    /// `key` came up: what that ends; none when it was never the surface's.
    pub fn key_up(&mut self, key: &str) -> Option<Vec<Message>> {
        // Shift may have gone down meanwhile, and made it a capital.
        let key = key.to_ascii_lowercase();
        let typed = self.down.remove(&key)?;
        Some(match typed {
            Typed::Note(_) | Typed::Pad(_) => self.release(&Holder::Key(key)),
            Typed::Sustain => self.set_sustain(false).into_iter().collect(),
            // Back to the middle, or where the other bend key still has it.
            Typed::Bend(_) => {
                let other = self.down.values().find_map(|typed| match typed {
                    Typed::Bend(to) => Some(*to),
                    _ => None,
                });
                self.set_bend(other.unwrap_or(0)).into_iter().collect()
            }
            Typed::Octave(_) | Typed::Velocity(_) | Typed::Modulation(_) => Vec::new(),
        })
    }

    /// The computer's keys play, or are the window's; what they held ends.
    pub fn set_typing(&mut self, on: bool) -> Vec<Message> {
        self.typing = on;
        self.passes = false;
        if on {
            return Vec::new();
        }
        let down: Vec<String> = self.down.keys().cloned().collect();
        down.iter().filter_map(|key| self.key_up(key)).flatten().collect()
    }
}

fn off(note: u8) -> Message {
    Message::Note {
        note,
        velocity: 0,
        on: false,
    }
}
