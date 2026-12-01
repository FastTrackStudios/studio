//! An input's settings in one word, so the MIDI callback reads them with
//! one atomic load.

use midi_device::{Channels, InputSettings};

const ENABLED: u64 = 1;
const CLOCK: u64 = 1 << 1;
const TRANSPORT: u64 = 1 << 2;
const CHANNELS_AT: u32 = 3;
const MAP_AT: u32 = 19;

/// `settings` as one word.
pub fn pack(settings: InputSettings) -> u64 {
    let flag = |on: bool, bit: u64| if on { bit } else { 0 };
    flag(settings.enabled, ENABLED)
        | flag(settings.clock, CLOCK)
        | flag(settings.transport, TRANSPORT)
        | (u64::from(settings.channels.0) << CHANNELS_AT)
        | (u64::from(settings.map_to.map_or(0, |channel| channel.clamp(1, 16))) << MAP_AT)
}

/// The settings a word holds.
pub fn unpack(word: u64) -> InputSettings {
    let map = ((word >> MAP_AT) & 0x1f) as u8;
    InputSettings {
        enabled: word & ENABLED != 0,
        clock: word & CLOCK != 0,
        transport: word & TRANSPORT != 0,
        channels: Channels(((word >> CHANNELS_AT) & 0xffff) as u16),
        map_to: (map != 0).then_some(map),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_the_word() {
        let all = [
            InputSettings::default(),
            InputSettings {
                enabled: true,
                channels: Channels(0b1010_0000_0000_0001),
                map_to: Some(16),
                clock: true,
                transport: false,
            },
            InputSettings {
                enabled: true,
                channels: Channels::ALL,
                map_to: Some(1),
                clock: false,
                transport: true,
            },
        ];
        for settings in all {
            assert_eq!(unpack(pack(settings)), settings);
        }
    }
}
