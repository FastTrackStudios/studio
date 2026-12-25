//! What is down on a keyboard as it's heard: the keys and the sustain
//! pedals, so they can be let go of when it goes.

use midi::MidiEvent;

const SUSTAIN: u8 = 64;

/// Keys and sustain pedals down, on every channel.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Held {
    /// A bit per pitch, by channel.
    keys: [u128; 16],
    /// A bit per channel.
    pedals: u16,
}

impl Held {
    /// `event` went by.
    pub(crate) fn hear(&mut self, event: &MidiEvent) {
        let [status, data, value] = event.bytes;
        let channel = status & 0x0f;
        let (keys, bit) = (&mut self.keys[usize::from(channel)], 1u128 << (data & 0x7f));
        match status & 0xf0 {
            0x90 if value > 0 => *keys |= bit,
            0x80 | 0x90 => *keys &= !bit,
            0xb0 if data == SUSTAIN && value >= 64 => self.pedals |= 1 << channel,
            0xb0 if data == SUSTAIN => self.pedals &= !(1 << channel),
            // All sound off, all notes off.
            0xb0 if data == 120 || data == 123 => *keys = 0,
            _ => {}
        }
    }

    /// Let go of everything down, each at frame `offset`: what `each` takes
    /// (true) is up from then on, the rest still down.
    pub(crate) fn let_go(&mut self, offset: u32, mut each: impl FnMut(MidiEvent) -> bool) {
        for (channel, keys) in (0u8..).zip(self.keys.iter_mut()) {
            while *keys != 0 {
                let pitch = keys.trailing_zeros() as u8;
                if !each(MidiEvent::note_off(offset, channel, pitch)) {
                    return;
                }
                *keys &= *keys - 1;
            }
            let pedal = 1 << channel;
            if self.pedals & pedal != 0 {
                let up = MidiEvent {
                    offset,
                    bytes: [0xb0 | channel, SUSTAIN, 0],
                };
                if !each(up) {
                    return;
                }
                self.pedals &= !pedal;
            }
        }
    }
}
