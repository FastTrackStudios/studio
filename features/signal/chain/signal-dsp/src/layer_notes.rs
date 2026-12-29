//! A layer's notes as they are played: [`signal::Notes`], and what it takes
//! to change them under the player's hands.
//!
//! What a held key started is remembered, so its release always ends that
//! very note, whatever the layer's keys, octave or channel have become
//! since. So is where every controller stands: a layer that stops following
//! the pedal while it is down is told it's up, and one that starts to
//! follow it is told it's down. Nothing hangs.

use alloc::boxed::Box;

use signal::Notes;

/// A MIDI message of up to three bytes.
pub type Message = [u8; 3];

/// No note is started, a controller hasn't been moved. No MIDI data byte
/// is this high.
const NONE: u8 = 0xff;

const CHANNELS: usize = 16;
const KEYS: usize = 128;

/// One value a key, or a controller, of each channel.
type Table = [[u8; KEYS]; CHANNELS];

/// The notes of a layer, played: hand it every message, and it gives on
/// what the layer's blocks are to hear. A layer that plays everything hears
/// each message alone and as it came. Real-time safe once made.
pub struct LayerNotes {
    notes: Notes,
    all: bool,
    /// The key each held one started, by channel.
    started: Box<Table>,
    /// Where each controller was last moved to, followed or not.
    controllers: Box<Table>,
    bends: [Option<[u8; 2]>; CHANNELS],
}

impl LayerNotes {
    #[must_use]
    pub fn new(notes: Notes) -> LayerNotes {
        LayerNotes {
            all: notes.is_all(),
            notes,
            started: Box::new([[NONE; KEYS]; CHANNELS]),
            controllers: Box::new([[NONE; KEYS]; CHANNELS]),
            bends: [None; CHANNELS],
        }
    }

    /// How hard the layer plays `key` struck with `velocity` (1 to 127);
    /// `None`: it isn't its note.
    #[must_use]
    pub fn strength(&self, channel: u8, key: u8, velocity: u8) -> Option<u8> {
        if self.all {
            return Some(velocity);
        }
        let struck = self.notes.hears(channel).then(|| self.notes.struck(key & 0x7f, velocity));
        struck.flatten().map(|(_, velocity)| velocity)
    }

    /// `message` arrives: `play` is called with what the layer's blocks
    /// hear of it, in order.
    pub fn hear(&mut self, message: Message, play: &mut impl FnMut(Message)) {
        let [status, data, value] = message;
        let channel = status & 0x0f;
        let (at, key) = (usize::from(channel), usize::from(data & 0x7f));
        let its = self.notes.hears(channel);
        match status & 0xf0 {
            0x90 if value > 0 => {
                let struck = if self.all {
                    Some((data & 0x7f, value))
                } else if its {
                    self.notes.struck(data & 0x7f, value)
                } else {
                    None
                };
                let Some((played, velocity)) = struck else { return };
                // Struck again without a release, now as another note.
                let before = core::mem::replace(&mut self.started[at][key], played);
                if before != NONE && before != played {
                    play([0x80 | channel, before, 0]);
                }
                play(if self.all { message } else { [status, played, velocity] });
            }
            0x80 | 0x90 => match core::mem::replace(&mut self.started[at][key], NONE) {
                // A key it never played: it was another layer's.
                NONE if !self.all => {}
                played if played == NONE || played == data => play(message),
                played => play([status, played, value]),
            },
            0xa0 => match self.started[at][key] {
                NONE if !self.all => {}
                played if played == NONE || played == data => play(message),
                played => play([status, played, value]),
            },
            0xb0 if data >= 120 => {
                self.mode(at, data);
                // Silence is for every layer.
                if its || data != RESET_CONTROLLERS {
                    play(message);
                }
            }
            0xb0 => {
                self.controllers[at][key] = value & 0x7f;
                if its && self.notes.follows(data) {
                    play(message);
                }
            }
            0xe0 => {
                self.bends[at] = Some([data, value]);
                if its {
                    play(message);
                }
            }
            0xc0 | 0xd0 if !its => {}
            _ => play(message),
        }
    }

    /// The layer plays `notes` from here on; the ones it played are left in
    /// their place, for the control side to free. `play` is called with
    /// what its blocks must hear of the change: held keys go on until they
    /// are released.
    pub fn change(&mut self, notes: &mut Notes, play: &mut impl FnMut(Message)) {
        core::mem::swap(&mut self.notes, notes);
        self.all = self.notes.is_all();
        let before = &*notes;
        for channel in 0..CHANNELS as u8 {
            let at = usize::from(channel);
            let (heard, hears) = (before.hears(channel), self.notes.hears(channel));
            for (controller, value) in (0u8..).zip(self.controllers[at]).filter(|(_, value)| *value != NONE) {
                let followed = heard && before.follows(controller);
                let follows = hears && self.notes.follows(controller);
                if follows != followed {
                    let value = if follows { value } else { at_rest(controller) };
                    play([0xb0 | channel, controller, value]);
                }
            }
            if let Some([low, high]) = self.bends[at].filter(|_| hears != heard) {
                let [low, high] = if hears { [low, high] } else { CENTRE };
                play([0xe0 | channel, low, high]);
            }
        }
    }

    /// A channel mode message: all sound or notes off, controllers reset.
    fn mode(&mut self, at: usize, mode: u8) {
        if mode == RESET_CONTROLLERS {
            for (controller, value) in (0u8..).zip(self.controllers[at].iter_mut()) {
                if *value != NONE && RESETS.contains(&controller) {
                    *value = at_rest(controller);
                }
            }
            self.bends[at] = self.bends[at].map(|_| CENTRE);
        } else if mode != LOCAL_CONTROL {
            self.started[at] = [NONE; KEYS];
        }
    }
}

const RESET_CONTROLLERS: u8 = 121;
const LOCAL_CONTROL: u8 = 122;

/// What "reset all controllers" resets, by the MIDI standard (RP-015): the
/// wheel, expression and the pedals; not volume and pan.
const RESETS: [u8; 7] = [1, 11, 64, 65, 66, 67, 69];

/// The pitch wheel let go.
const CENTRE: [u8; 2] = [0, 64];

/// Where controller `controller` changes nothing: volume and expression
/// open, balance and pan in the middle, wheel and pedals up.
const fn at_rest(controller: u8) -> u8 {
    match controller {
        7 | 11 => 127,
        8 | 10 => 64,
        _ => 0,
    }
}
