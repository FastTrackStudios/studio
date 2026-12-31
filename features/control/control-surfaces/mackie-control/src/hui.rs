//! The Mackie HUI wire: three-byte control changes and short system
//! exclusives. A button is a zone and a port (`0f zz`, then `2f 4p` pressed
//! or `2f 0p` let go), its light the same pair the other way (`0c`, `2c`);
//! a fader's place is two messages, its high half first. So what a message
//! says depends on the one before it: [`Decoder`].
//!
//! The surface goes offline when it hears no [`PING`] for two seconds.

use crate::mcu::{RingMode, STRIPS};

/// What the surface must hear every second.
pub const PING: [u8; 3] = [0x90, 0x00, 0x00];

/// What starts each system exclusive.
const HEADER: [u8; 6] = [0xf0, 0x00, 0x00, 0x66, 0x05, 0x00];
/// Characters on a strip's display.
pub const NAME: usize = 4;

/// A button, by where it's wired.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Switch {
    pub zone: u8,
    pub port: u8,
}

/// The buttons of the surface that aren't on a strip, by the name the same
/// button has on Mackie Control.
const NAMED: [(&str, Switch); 21] = {
    const fn at(zone: u8, port: u8) -> Switch {
        Switch { zone, port }
    }
    [
        ("control", at(0x08, 0)),
        ("shift", at(0x08, 1)),
        ("undo", at(0x08, 3)),
        ("alt", at(0x08, 4)),
        ("option", at(0x08, 5)),
        ("save", at(0x08, 7)),
        ("channel_left", at(0x0a, 0)),
        ("bank_left", at(0x0a, 1)),
        ("channel_right", at(0x0a, 2)),
        ("bank_right", at(0x0a, 3)),
        // Its "assign" key; there's none called flip.
        ("flip", at(0x0c, 0)),
        ("rewind", at(0x0e, 1)),
        ("fast_forward", at(0x0e, 2)),
        ("stop", at(0x0e, 3)),
        ("play", at(0x0e, 4)),
        ("record", at(0x0e, 5)),
        ("auto_trim", at(0x18, 0)),
        ("auto_latch", at(0x18, 1)),
        ("auto_read", at(0x18, 2)),
        ("auto_write", at(0x18, 4)),
        ("auto_touch", at(0x18, 5)),
    ]
};

/// The buttons of a strip, by port.
const ON_STRIP: [(&str, u8); 4] = [("select", 1), ("mute", 2), ("solo", 3), ("rec", 7)];
/// The port of a strip's touch sensor.
const TOUCH: u8 = 0;

/// Button `name`: `play`, or a strip's, `mute3`.
#[must_use]
pub fn switch(name: &str) -> Option<Switch> {
    if let Some((_, switch)) = NAMED.iter().find(|(is, _)| *is == name) {
        return Some(*switch);
    }
    let digit = name.find(|c: char| c.is_ascii_digit())?;
    let strip: u8 = name[digit..].parse().ok()?;
    let (_, port) = ON_STRIP.iter().find(|(is, _)| *is == &name[..digit])?;
    (1..=8).contains(&strip).then(|| Switch {
        zone: strip - 1,
        port: *port,
    })
}

/// What `switch` is called, as [`switch`] takes it.
#[must_use]
pub fn name(switch: Switch) -> Option<String> {
    if usize::from(switch.zone) < STRIPS {
        let (name, _) = ON_STRIP.iter().find(|(_, port)| *port == switch.port)?;
        return Some(format!("{name}{}", switch.zone + 1));
    }
    let (name, _) = NAMED.iter().find(|(_, is)| *is == switch)?;
    Some((*name).to_string())
}

/// What a hand did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// A fader is at `pos` (0 to 16383).
    Fader {
        strip: u8,
        pos: u16,
    },
    Touch {
        strip: u8,
        touched: bool,
    },
    /// A knob turned `delta` detents, clockwise above zero.
    Knob {
        strip: u8,
        delta: i8,
    },
    Button {
        switch: Switch,
        pressed: bool,
    },
}

/// Reads what a surface sends, message by message.
#[derive(Debug, Clone, Default)]
pub struct Decoder {
    /// The zone the next port is in.
    zone: u8,
    /// Each fader's high half, till its low half comes.
    high: [u8; STRIPS],
}

impl Decoder {
    /// What `message` completes, if anything (its answer to a ping doesn't).
    pub fn read(&mut self, message: &[u8]) -> Option<Input> {
        let &[0xb0, control, value] = message else { return None };
        let strip = control & 0x0f;
        let on_strip = usize::from(strip) < STRIPS;
        match control {
            0x00..=0x07 => {
                self.high[usize::from(strip)] = value & 0x7f;
                None
            }
            0x20..=0x27 => Some(Input::Fader {
                strip,
                pos: u16::from(self.high[usize::from(strip)]) << 7 | u16::from(value & 0x7f),
            }),
            0x0f => {
                self.zone = value;
                None
            }
            0x2f => {
                let (switch, pressed) = (
                    Switch {
                        zone: self.zone,
                        port: value & 0x07,
                    },
                    value & 0x40 != 0,
                );
                Some(if usize::from(switch.zone) < STRIPS && switch.port == TOUCH {
                    Input::Touch {
                        strip: switch.zone,
                        touched: pressed,
                    }
                } else {
                    Input::Button { switch, pressed }
                })
            }
            0x40..=0x47 if on_strip => {
                let by = (value & 0x3f) as i8;
                Some(Input::Knob {
                    strip,
                    delta: if value & 0x40 != 0 { by } else { -by },
                })
            }
            _ => None,
        }
    }
}

/// Fader `strip`'s motor sent to `pos`.
#[must_use]
pub fn encode_fader(strip: u8, pos: u16) -> [Vec<u8>; 2] {
    let (high, low) = ((pos >> 7) as u8 & 0x7f, pos as u8 & 0x7f);
    [vec![0xb0, strip, high], vec![0xb0, 0x20 | strip, low]]
}

/// `switch`'s light.
#[must_use]
pub fn encode_light(switch: Switch, lit: bool) -> [Vec<u8>; 2] {
    let port = if lit { 0x40 } else { 0 } | switch.port;
    [vec![0xb0, 0x0c, switch.zone], vec![0xb0, 0x2c, port]]
}

/// Knob `strip`'s ring at `value`, 1 (left) to 11; 0 is dark.
#[must_use]
pub fn encode_ring(strip: u8, mode: RingMode, value: u8) -> Vec<u8> {
    vec![0xb0, 0x10 | strip, (mode as u8) << 4 | value.min(11)]
}

/// Strip `strip`'s display: the first of `text` it has room for.
#[must_use]
pub fn encode_name(strip: u8, text: &str) -> Vec<u8> {
    let plain = |c: char| if (' '..='~').contains(&c) { c as u8 } else { b'?' };
    let shown = text.chars().map(plain).chain(std::iter::repeat(b' ')).take(NAME);
    HEADER.into_iter().chain([0x10, strip]).chain(shown).chain([0xf7]).collect()
}

/// Both sides of strip `strip`'s meter at a peak of `db`.
#[must_use]
pub fn encode_meter(strip: u8, db: f64) -> [Vec<u8>; 2] {
    // What lights each segment, from the bottom.
    const FROM: [f64; 12] = [-60.0, -50.0, -40.0, -30.0, -20.0, -14.0, -10.0, -8.0, -6.0, -4.0, -2.0, 0.0];
    let level = FROM.iter().take_while(|from| db >= **from).count() as u8;
    [vec![0xa0, strip, level], vec![0xa0, strip, 0x10 | level]]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(messages: &[[u8; 3]]) -> Vec<Input> {
        let mut decoder = Decoder::default();
        messages.iter().filter_map(|message| decoder.read(message)).collect()
    }

    #[test]
    fn a_button_is_its_zone_then_its_port() {
        let solo = |pressed| Input::Button {
            switch: switch("solo5").unwrap(),
            pressed,
        };
        assert_eq!(
            read(&[[0xb0, 0x0f, 0x04], [0xb0, 0x2f, 0x43], [0xb0, 0x0f, 0x04], [0xb0, 0x2f, 0x03]]),
            [solo(true), solo(false)]
        );
        let play = Switch { zone: 0x0e, port: 4 };
        assert_eq!(
            read(&[[0xb0, 0x0f, 0x0e], [0xb0, 0x2f, 0x44]]),
            [Input::Button {
                switch: play,
                pressed: true
            }]
        );
        assert_eq!(name(play).as_deref(), Some("play"));
    }

    #[test]
    fn a_fader_is_touched_then_moved_in_two_halves() {
        assert_eq!(
            read(&[[0xb0, 0x0f, 0x02], [0xb0, 0x2f, 0x40], [0xb0, 0x02, 0x40], [0xb0, 0x22, 0x20]]),
            [
                Input::Touch { strip: 2, touched: true },
                Input::Fader {
                    strip: 2,
                    pos: 0x40 << 7 | 0x20
                }
            ]
        );
    }

    #[test]
    fn a_fader_sent_reads_back_where_it_was_sent() {
        for pos in [0, 1, 127, 128, 9_000, 16_383] {
            let mut decoder = Decoder::default();
            let read: Vec<_> = encode_fader(7, pos).iter().filter_map(|message| decoder.read(message)).collect();
            assert_eq!(read, [Input::Fader { strip: 7, pos }]);
        }
    }

    #[test]
    fn a_knob_turns_right_above_forty_and_left_below() {
        assert_eq!(
            read(&[[0xb0, 0x40, 0x43], [0xb0, 0x47, 0x02]]),
            [Input::Knob { strip: 0, delta: 3 }, Input::Knob { strip: 7, delta: -2 }]
        );
        assert_eq!(read(&[[0x90, 0x00, 0x7f]]), [], "its answer to a ping");
    }

    #[test]
    fn every_button_has_a_name_that_finds_it() {
        let strips = (1..=8).flat_map(|n| ON_STRIP.map(|(name, _)| format!("{name}{n}")));
        for named in NAMED.iter().map(|(name, _)| (*name).to_owned()).chain(strips) {
            assert_eq!(switch(&named).and_then(name), Some(named));
        }
        assert_eq!((switch("mute9"), switch("mute"), switch("jog")), (None, None, None));
    }

    #[test]
    fn a_light_a_ring_a_name_and_a_meter_as_the_surface_reads_them() {
        assert_eq!(
            encode_light(switch("bank_right").unwrap(), true),
            [vec![0xb0, 0x0c, 0x0a], vec![0xb0, 0x2c, 0x43]]
        );
        assert_eq!(encode_ring(1, RingMode::BoostCut, 6), [0xb0, 0x11, 0x16]);
        assert_eq!(
            encode_name(2, "Overheads"),
            [0xf0, 0, 0, 0x66, 5, 0, 0x10, 2, b'O', b'v', b'e', b'r', 0xf7]
        );
        assert_eq!(encode_name(0, "é"), [0xf0, 0, 0, 0x66, 5, 0, 0x10, 0, b'?', b' ', b' ', b' ', 0xf7]);
        assert_eq!(encode_meter(3, 0.0), [vec![0xa0, 3, 0x0c], vec![0xa0, 3, 0x1c]]);
        assert_eq!(encode_meter(0, -9.0)[0], [0xa0, 0, 7]);
        assert_eq!(encode_meter(0, -90.0)[0], [0xa0, 0, 0]);
    }
}
