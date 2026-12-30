//! The Mackie Control wire to and from the profile's control ids
//! (`profiles/mackie-control.json`): strip controls are `fader1`–`fader8`,
//! `vpot`, `rec`, `solo`, `mute`, `select`, `name` and `value` (the
//! scribble strip's rows), `meter`; the master fader is `master`; the
//! named buttons are their names (`play`, `bank_right`, `shift`).

use mackie_control::mcu::{self, Button, SurfaceInput};

/// What a hand did on the surface.
#[derive(Debug, Clone, PartialEq)]
pub enum Gesture {
    /// A fader moved to `pos` (0 to 16383).
    Moved {
        control: String,
        pos: u16,
    },
    /// An encoder turned `detents` (negative: counter-clockwise).
    Turned {
        control: String,
        detents: i8,
    },
    Pressed {
        control: String,
        pressed: bool,
    },
    /// A fader's touch sensor (`strip` 8 is the master).
    Touched {
        strip: u8,
        touched: bool,
    },
}

fn strip_name(kind: &str, strip: u8) -> String {
    format!("{kind}{}", strip + 1)
}

/// A named button's control id.
fn button_name(button: Button) -> Option<String> {
    Some(match button {
        Button::Rec(strip) => strip_name("rec", strip),
        Button::Solo(strip) => strip_name("solo", strip),
        Button::Mute(strip) => strip_name("mute", strip),
        Button::Select(strip) => strip_name("select", strip),
        Button::Play => "play".into(),
        Button::Stop => "stop".into(),
        Button::Record => "record".into(),
        Button::Rewind => "rewind".into(),
        Button::FastForward => "fast_forward".into(),
        Button::BankLeft => "bank_left".into(),
        Button::BankRight => "bank_right".into(),
        Button::ChannelLeft => "channel_left".into(),
        Button::ChannelRight => "channel_right".into(),
        Button::Shift => "shift".into(),
        Button::Option => "option".into(),
        Button::Control => "control".into(),
        Button::Alt => "alt".into(),
        _ => return None,
    })
}

/// The gesture a message from the surface is, if it's one.
pub fn gesture(bytes: &[u8]) -> Option<Gesture> {
    Some(match mcu::decode(bytes)? {
        SurfaceInput::Fader { strip, pos } if usize::from(strip) < mcu::STRIPS => Gesture::Moved {
            control: strip_name("fader", strip),
            pos,
        },
        SurfaceInput::Fader { pos, .. } => Gesture::Moved {
            control: "master".into(),
            pos,
        },
        SurfaceInput::FaderTouch { strip, touched } => Gesture::Touched { strip, touched },
        SurfaceInput::VPot { strip, delta } => Gesture::Turned {
            control: strip_name("vpot", strip),
            detents: delta,
        },
        SurfaceInput::Button { button, pressed } => Gesture::Pressed {
            control: button_name(button)?,
            pressed,
        },
        SurfaceInput::VPotPress { .. } | SurfaceInput::Jog { .. } => return None,
    })
}

/// A strip control's kind and strip (0 to 7) from its id: `mute3` is
/// (`mute`, 2).
pub fn on_strip(control: &str) -> Option<(&str, u8)> {
    let at = control.find(|c: char| c.is_ascii_digit())?;
    let strip: u8 = control[at..].parse().ok()?;
    (1..=8).contains(&strip).then(|| (&control[..at], strip - 1))
}

/// The button whose light a control id is.
pub fn light(control: &str) -> Option<Button> {
    Some(match on_strip(control)? {
        ("rec", strip) => Button::Rec(strip),
        ("solo", strip) => Button::Solo(strip),
        ("mute", strip) => Button::Mute(strip),
        ("select", strip) => Button::Select(strip),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mackie_messages_are_the_profile_s_controls() {
        assert_eq!(
            gesture(&[0xe2, 0x00, 0x40]),
            Some(Gesture::Moved {
                control: "fader3".into(),
                pos: 8192
            })
        );
        assert_eq!(
            gesture(&[0xe8, 0x7f, 0x7f]),
            Some(Gesture::Moved {
                control: "master".into(),
                pos: 16383
            })
        );
        assert_eq!(gesture(&[0x90, 0x68, 0x7f]), Some(Gesture::Touched { strip: 0, touched: true }));
        assert_eq!(
            gesture(&[0x90, 0x10, 0x7f]),
            Some(Gesture::Pressed {
                control: "mute1".into(),
                pressed: true
            })
        );
        assert_eq!(
            gesture(&[0x90, 0x5e, 0x00]),
            Some(Gesture::Pressed {
                control: "play".into(),
                pressed: false
            })
        );
        assert_eq!(
            gesture(&[0xb0, 0x11, 0x41]),
            Some(Gesture::Turned {
                control: "vpot2".into(),
                detents: -1
            })
        );
        assert_eq!(gesture(&[0xf8]), None);
        assert_eq!(
            (on_strip("value8"), on_strip("master"), light("solo4")),
            (Some(("value", 7)), None, Some(Button::Solo(3)))
        );
    }
}

/// Physical fader and its gain even while banked past the last track.
pub fn fader(bytes: &[u8]) -> Option<(u8, f64)> {
    let SurfaceInput::Fader { strip, pos } = mcu::decode(bytes)? else {
        return None;
    };
    Some((strip, mackie_control::taper::fader_to_volume(pos)))
}
