//! Which finger holds what: a press is followed wherever it goes until it's
//! let go, several at once.

use dioxus::prelude::*;
use play_surface::chords::Chord;
use play_surface::pads::Pad;
use play_surface::{Holder, Message, Surface, keys};

use crate::bar::{self, Turned};

/// What a finger has hold of. Places are the window's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Held {
    /// The keys, at `origin`: it plays each it comes to.
    Keys { origin: (f64, f64), size: (f64, f64), whites: u8 },
    /// The whole piano, drawn from `left`.
    Overview { left: f64, width: f64, whites: u8 },
    /// A bar, from where it stood (0 to 1) as it was pressed at `x`.
    Bar { turns: Turned, from: f64, x: f64 },
    /// A pad: only let go of.
    Pad,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Hands {
    held: Signal<Vec<(i32, Held)>>,
    surface: Signal<Surface>,
    onplay: EventHandler<Vec<Message>>,
}

impl Hands {
    pub fn new(surface: Signal<Surface>, onplay: EventHandler<Vec<Message>>) -> Hands {
        let held = use_signal(Vec::new);
        Hands { held, surface, onplay }
    }

    /// `finger` went down on `held`, at `at`.
    pub fn hold(self, finger: i32, held: Held, at: (f64, f64)) {
        self.take(finger, held);
        if let Held::Keys { origin, size, whites } = held {
            let low = self.surface.peek().low;
            if let Some(note) = key_under(at, origin, size, low, whites) {
                self.play(|surface| surface.press(Holder::Finger(finger), vec![note]));
            }
        } else {
            self.moved(finger, at);
        }
    }

    pub fn press(self, finger: i32, chord: &Chord) {
        self.take(finger, Held::Pad);
        self.play(|surface| surface.play_chord(Holder::Finger(finger), chord));
    }

    pub fn strike(self, finger: i32, pad: &Pad) {
        self.take(finger, Held::Pad);
        self.play(|surface| surface.strike(Holder::Finger(finger), pad));
    }

    pub fn moved(self, finger: i32, at: (f64, f64)) {
        let held = self.held.peek().iter().find(|(id, _)| *id == finger).map(|(_, held)| *held);
        let mut surface = self.surface;
        match held {
            Some(Held::Keys { origin, size, whites }) => {
                let low = surface.peek().low;
                // Off the keys it holds the last it was on.
                if let Some(note) = key_under(at, origin, size, low, whites) {
                    self.play(|surface| surface.slide(Holder::Finger(finger), note));
                }
            }
            Some(Held::Overview { left, width, whites }) => {
                let middle = i16::from(keys::overview_note((at.0 - left) / width.max(1.0)));
                // Twelve semitones to seven white keys: half of them under it.
                let to = middle - i16::from(whites) * 6 / 7;
                if surface.peek().low != low_of(to) {
                    surface.write().set_low(to);
                }
            }
            Some(Held::Bar { turns, from, x }) => self.turn(turns, bar::turned(from, at.0 - x)),
            Some(Held::Pad) | None => {}
        }
    }

    pub fn done(mut self, finger: i32) {
        let at = self.held.peek().iter().position(|(id, _)| *id == finger);
        let Some(at) = at else { return };
        let (_, held) = self.held.write().remove(at);
        match held {
            Held::Keys { .. } | Held::Pad => self.play(|surface| surface.release(&Holder::Finger(finger))),
            Held::Bar { turns: Turned::Bend, .. } => self.turn(Turned::Bend, 0.5),
            Held::Bar { .. } | Held::Overview { .. } => {}
        }
    }

    /// `turns` set to `to`, 0 to 1.
    pub fn turn(self, turns: Turned, to: f64) {
        self.play(|surface| turns.set(surface, to).into_iter().collect());
    }

    fn take(mut self, finger: i32, held: Held) {
        let mut all = self.held.write();
        all.retain(|(id, _)| *id != finger);
        all.push((finger, held));
    }

    fn play(self, what: impl FnOnce(&mut Surface) -> Vec<Message>) {
        let mut surface = self.surface;
        let messages = what(&mut surface.write());
        if !messages.is_empty() {
            self.onplay.call(messages);
        }
    }
}

fn low_of(to: i16) -> u8 {
    let mut surface = Surface::default();
    surface.set_low(to);
    surface.low
}

/// The key under a finger at `at`, the keys drawn at `origin`.
fn key_under(at: (f64, f64), origin: (f64, f64), size: (f64, f64), low: u8, whites: u8) -> Option<u8> {
    let (x, y) = ((at.0 - origin.0) / size.0.max(1.0), (at.1 - origin.1) / size.1.max(1.0));
    keys::key_at(x, y, low, whites)
}
