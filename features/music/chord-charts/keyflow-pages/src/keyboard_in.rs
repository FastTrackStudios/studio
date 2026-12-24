//! Notes entered from a MIDI keyboard, MuseScore's step input: in note
//! input a key pressed enters its pitch at the cursor, and those pressed
//! while it's still held join its chord ([`HeldKeys`]). Out of note input
//! the keyboard does nothing here.
//!
//! The app hands in what its keyboards play ([`MidiKeys`], in the window's
//! [`Supply`](crate::supply::Supply)); this crate opens no port.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use chart::ChartViewAction;
use dioxus::prelude::*;
use keyflow_lang::edit::Mode;

use crate::state::Keyflow;

/// What the MIDI keyboards play, each message's bytes as it came.
#[derive(Clone)]
pub struct MidiKeys(pub Rc<Receiver<Vec<u8>>>);

impl PartialEq for MidiKeys {
    fn eq(&self, other: &MidiKeys) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// How often the keyboards are listened to while notes are entered. One
/// note goes in a look: the next is entered on the page drawn with it.
const ENTERING: Duration = Duration::from_millis(10);

/// How often what they play is thrown away otherwise.
const IDLE: Duration = Duration::from_millis(100);

/// The controllers "all sound off" and "all notes off".
const ALL_OFF: [u8; 2] = [120, 123];

/// The keys held of the notes being entered, by channel and note.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct HeldKeys(BTreeSet<(u8, u8)>);

impl HeldKeys {
    /// What `message` enters: a key pressed its pitch, added to the chord
    /// when another is held. A key let go (a note-on at velocity 0 too)
    /// enters nothing, nor does anything that isn't a key.
    pub fn hear(&mut self, message: &[u8]) -> Option<ChartViewAction> {
        let &[status, note, value] = message else { return None };
        let key = (status & 0x0f, note);
        match status & 0xf0 {
            0x90 if value > 0 => {
                let add = !self.0.is_empty();
                // One held already (a keyboard heard on two ports) is one key.
                self.0.insert(key).then_some(ChartViewAction::EnterPitch { note, add })
            }
            0x80 | 0x90 => {
                self.0.remove(&key);
                None
            }
            0xb0 if ALL_OFF.contains(&note) => {
                self.let_go();
                None
            }
            _ => None,
        }
    }

    /// Every key let go: the next one begins a chord.
    pub fn let_go(&mut self) {
        self.0.clear();
    }
}

/// The window's MIDI keyboards, if the app hands any in, entering notes on
/// the chart shown while it's in note input.
pub fn use_keyboard(keyflow: Keyflow) {
    use_future(move || async move {
        let keyboard = keyflow.supply.peek().as_ref().and_then(|supply| supply.keyboard.clone());
        let Some(MidiKeys(played)) = keyboard else { return };
        let mut held = HeldKeys::default();
        loop {
            let entering = matches!(keyflow.page.peek().input.mode, Mode::NoteName | Mode::Duration);
            if entering {
                if let Some(action) = played.try_iter().find_map(|message| held.hear(&message)) {
                    // No chart shown (Home): nothing to enter it on.
                    let _ = keyflow.keys().run(action);
                }
            } else {
                played.try_iter().for_each(drop);
                held.let_go();
            }
            futures_timer::Delay::new(if entering { ENTERING } else { IDLE }).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What each of `messages` enters, in order.
    fn entered(messages: &[[u8; 3]]) -> Vec<(u8, bool)> {
        let mut held = HeldKeys::default();
        let actions = messages.iter().filter_map(|message| held.hear(message));
        actions
            .map(|action| match action {
                ChartViewAction::EnterPitch { note, add } => (note, add),
                other => panic!("a key entered {other:?}"),
            })
            .collect()
    }

    #[test]
    fn keys_held_together_are_a_chord_and_one_after_another_are_notes() {
        assert_eq!(
            entered(&[[0x90, 60, 90], [0x90, 64, 80], [0x90, 67, 70]]),
            [(60, false), (64, true), (67, true)]
        );
        assert_eq!(
            entered(&[[0x90, 60, 90], [0x80, 60, 0], [0x90, 62, 90]]),
            [(60, false), (62, false)]
        );
    }

    #[test]
    fn a_note_on_at_velocity_0_lets_the_key_go() {
        assert_eq!(
            entered(&[[0x90, 60, 90], [0x90, 60, 0], [0x90, 62, 90]]),
            [(60, false), (62, false)]
        );
    }

    #[test]
    fn a_pedal_and_the_clock_enter_nothing_and_all_notes_off_lets_go() {
        assert_eq!(HeldKeys::default().hear(&[0xf8]), None);
        assert_eq!(
            entered(&[[0xb0, 64, 127], [0x90, 60, 90], [0xb0, 123, 0], [0x90, 62, 90]]),
            [(60, false), (62, false)]
        );
    }
}
