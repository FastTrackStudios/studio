//! What was last said on each channel, so what a synth is to be put on can be
//! told from what it's on: after a jump, or once it's plugged in again.

use crate::LEANED_ON;

/// The sustain pedal's controller.
const SUSTAIN: u8 = LEANED_ON[1];

/// No value: a message's are 0 to 127.
pub const UNSAID: u8 = 0xff;

/// What was last said on each channel: its controllers, program, pressure
/// and bend.
#[derive(Debug, Clone)]
pub struct Channels {
    pub controllers: [[u8; 128]; 16],
    pub programs: [u8; 16],
    pub pressures: [u8; 16],
    pub bends: [Option<[u8; 2]>; 16],
}

impl Channels {
    /// Nothing said on any.
    pub const UNSAID: Channels = Channels {
        controllers: [[UNSAID; 128]; 16],
        programs: [UNSAID; 16],
        pressures: [UNSAID; 16],
        bends: [None; 16],
    };

    /// `bytes` was sent.
    pub fn say(&mut self, bytes: [u8; 3]) {
        let channel = usize::from(bytes[0] & 0x0f);
        match bytes[0] & 0xf0 {
            0xb0 => {
                self.controllers[channel][usize::from(bytes[1])] = bytes[2];
                // A bank is taken up by the program after it.
                if matches!(bytes[1], 0 | 32) {
                    self.programs[channel] = UNSAID;
                }
            }
            0xc0 => self.programs[channel] = bytes[1],
            0xd0 => self.pressures[channel] = bytes[1],
            0xe0 => self.bends[channel] = Some([bytes[1], bytes[2]]),
            _ => {}
        }
    }

    /// Send the controllers, programs and pressures that `said` has otherwise, a
    /// channel's controllers before its program, as a bank is chosen first;
    /// whether `send` had room for all of them. Real-time safe.
    pub fn catch_up(&self, said: &mut Channels, mut send: impl FnMut([u8; 3]) -> bool) -> bool {
        let mut say = |bytes, said: &mut Channels| {
            let sent = send(bytes);
            if sent {
                said.say(bytes);
            }
            sent
        };
        for channel in 0..16_u8 {
            let at = usize::from(channel);
            for controller in (0..128_u8).filter(|controller| stays(*controller)) {
                let value = self.controllers[at][usize::from(controller)];
                let other = value != UNSAID && value != said.controllers[at][usize::from(controller)];
                if other && !say([0xb0 | channel, controller, value], said) {
                    return false;
                }
            }
            let other = self.programs[at] != UNSAID && self.programs[at] != said.programs[at];
            if other && !say([0xc0 | channel, self.programs[at], 0], said) {
                return false;
            }
            let other = self.pressures[at] != UNSAID && self.pressures[at] != said.pressures[at];
            if other && !say([0xd0 | channel, self.pressures[at], 0], said) {
                return false;
            }
        }
        true
    }
}

/// Whether `controller` is a value that stays: not one that acts as it's
/// sent, or means something only after another (parameter numbers and their
/// data, and the channel modes), nor the pedal, which has its own.
pub fn stays(controller: u8) -> bool {
    !matches!(controller, 6 | 38 | SUSTAIN | 96..=101 | 120..)
}
