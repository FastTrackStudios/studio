//! Each wire to and from the profile's control ids
//! (`profiles/mackie-control.json`), whichever a surface talks: strip
//! controls are `fader1`–`fader8`,
//! `vpot`, `press` (the knob pushed), `rec`, `solo`, `mute`, `select`, `name` and `value` (the
//! scribble strip's rows), `meter`; the master fader is `master`; the
//! named buttons are their names (`play`, `bank_right`, `shift`).
//!
//! Over the network (OSC) they're addresses, `n` from 1:
//!
//! | Address | Takes |
//! |---|---|
//! | `/strip/<n>/volume`, `/master/volume` | the fader's place, 0 to 1 |
//! | `/strip/<n>/pan` | −1 to 1 |
//! | `/strip/<n>/mute`, `solo`, `rec`, `select`, `press` | 1 or 0; nothing swaps it |
//! | `/strip/<n>/touch`, `/master/touch` | 1 held, 0 let go |
//! | `/bank/next`, `previous`, `/channel/next`, `previous`, `/flip`, `/<button>` | a press: nothing, or 1 |
//!
//! and the same are sent back as they change, with `/strip/<n>/name`,
//! `/value` and `/meter`. Any other MIDI controller's are the messages
//! themselves: `cc1.20` (channel 1, controller 20), `note1.60`, `bend1`.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use control_surface::{ControlKind, Shown, Wire};
use mackie_control::hui;
use mackie_control::mcu::{self, AssignKey, Button, RingMode, SurfaceInput};

use crate::osc::{self, Argument, Message};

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
    /// Set on or off, not swapped.
    Switched {
        control: String,
        on: bool,
    },
    /// A fader's touch sensor.
    Touched {
        control: String,
        touched: bool,
    },
}

impl Gesture {
    #[must_use]
    pub fn control(&self) -> &str {
        match self {
            Gesture::Moved { control, .. }
            | Gesture::Turned { control, .. }
            | Gesture::Pressed { control, .. }
            | Gesture::Switched { control, .. }
            | Gesture::Touched { control, .. } => control,
        }
    }

    /// What kind of control does this.
    #[must_use]
    pub fn kind(&self) -> ControlKind {
        match self {
            Gesture::Moved { .. } => ControlKind::Knob,
            Gesture::Turned { .. } => ControlKind::Encoder,
            Gesture::Pressed { .. } | Gesture::Switched { .. } => ControlKind::Button,
            Gesture::Touched { .. } => ControlKind::Fader,
        }
    }
}

/// The top of a fader's travel.
pub const TOP: u16 = 16_383;

/// What `bytes` on `wire` are, in order; `hui` remembers what HUI's last
/// message said of the next.
pub fn gestures(wire: Wire, hui: &mut hui::Decoder, bytes: &[u8]) -> Vec<Gesture> {
    match wire {
        Wire::Mackie => gesture(bytes).into_iter().collect(),
        Wire::Hui => hui.read(bytes).and_then(of_hui).into_iter().collect(),
        Wire::Osc => osc::decode(bytes).iter().filter_map(of_osc).collect(),
        Wire::Midi => of_midi(bytes).into_iter().collect(),
    }
}

fn of_hui(input: hui::Input) -> Option<Gesture> {
    Some(match input {
        hui::Input::Fader { strip, pos } => Gesture::Moved {
            control: strip_name("fader", strip),
            pos,
        },
        hui::Input::Touch { strip, touched } => Gesture::Touched {
            control: strip_name("fader", strip),
            touched,
        },
        hui::Input::Knob { strip, delta } => Gesture::Turned {
            control: strip_name("vpot", strip),
            detents: delta,
        },
        hui::Input::Button { switch, pressed } => Gesture::Pressed {
            control: hui::name(switch)?,
            pressed,
        },
    })
}

/// The buttons whose address isn't their id.
const PAGED: [(&str, &str); 4] = [
    ("/bank/next", "bank_right"),
    ("/bank/previous", "bank_left"),
    ("/channel/next", "channel_right"),
    ("/channel/previous", "channel_left"),
];

/// A strip's (or the master's) controls, by the last word of their address.
const ON_STRIP: [(&str, &str); 10] = [
    ("volume", "fader"),
    ("pan", "vpot"),
    ("mute", "mute"),
    ("solo", "solo"),
    ("rec", "rec"),
    ("select", "select"),
    ("press", "press"),
    ("name", "name"),
    ("value", "value"),
    ("meter", "meter"),
];

/// `place` of the way up a fader.
fn at(place: f64) -> u16 {
    (place.clamp(0.0, 1.0) * f64::from(TOP)).round() as u16
}

fn of_osc(message: &Message) -> Option<Gesture> {
    let number = match message.arguments.first() {
        None => None,
        Some(Argument::Number(value)) => Some(*value),
        Some(Argument::Switch(on)) => Some(f64::from(u8::from(*on))),
        Some(Argument::Text(_)) => return None,
    };
    let address = message.address.as_str();
    let on = |control: String| match number {
        None => Gesture::Pressed { control, pressed: true },
        Some(value) => Gesture::Switched { control, on: value >= 0.5 },
    };
    if let Some((_, control)) = PAGED.iter().find(|(is, _)| *is == address) {
        return Some(on((*control).to_owned()));
    }
    let parts: Vec<&str> = address.split('/').skip(1).collect();
    let (what, name): (&str, Box<dyn Fn(&str) -> String>) = match parts[..] {
        ["master", what] => (what, Box::new(|_| "master".to_owned())),
        ["strip", strip, what] => {
            let strip: u8 = strip.parse().ok().filter(|strip| (1..=8).contains(strip))?;
            (what, Box::new(move |kind| strip_name(kind, strip - 1)))
        }
        [button] => return Some(on(button.to_owned())),
        _ => return None,
    };
    match what {
        "volume" => Some(Gesture::Moved {
            control: name("fader"),
            pos: at(number?),
        }),
        "touch" => Some(Gesture::Touched {
            control: name("fader"),
            touched: number? >= 0.5,
        }),
        _ if parts[0] == "master" => None,
        "pan" => Some(Gesture::Moved {
            control: name("vpot"),
            pos: at((number? + 1.0) / 2.0),
        }),
        "mute" | "solo" | "rec" | "select" | "press" => Some(on(name(what))),
        _ => None,
    }
}

/// Where a control is told what it shows.
fn address(control: &str) -> String {
    if let Some((address, _)) = PAGED.iter().find(|(_, is)| *is == control) {
        return (*address).to_owned();
    }
    match (control, on_strip(control)) {
        ("master", _) => "/master/volume".to_owned(),
        (_, Some((kind, strip))) => {
            let word = ON_STRIP.iter().find(|(_, is)| *is == kind).map_or(kind, |(word, _)| *word);
            format!("/strip/{}/{word}", strip + 1)
        }
        _ => format!("/{control}"),
    }
}

/// Whether `bytes` are a knob, fader, wheel or key moved: not one let go.
#[must_use]
pub fn is_a_control(bytes: &[u8]) -> bool {
    of_midi(bytes).is_some_and(|gesture| !matches!(gesture, Gesture::Pressed { pressed: false, .. }))
}

/// Any controller's message, as the control of its own it is.
fn of_midi(bytes: &[u8]) -> Option<Gesture> {
    let &[status, first, second] = bytes else { return None };
    let channel = (status & 0x0f) + 1;
    // 127 is the top.
    let wide = |value: u8| u16::from(value & 0x7f) << 7 | u16::from(value & 0x7f);
    let note = |pressed| Gesture::Pressed {
        control: format!("note{channel}.{first}"),
        pressed,
    };
    Some(match status & 0xf0 {
        0xb0 => Gesture::Moved {
            control: format!("cc{channel}.{first}"),
            pos: wide(second),
        },
        0xe0 => Gesture::Moved {
            control: format!("bend{channel}"),
            pos: u16::from(second & 0x7f) << 7 | u16::from(first & 0x7f),
        },
        0x90 => note(second > 0),
        0x80 => note(false),
        _ => return None,
    })
}

/// `control`'s own message, saying `what` (`place` of the way up for a
/// fader or a knob).
fn to_midi(control: &str, what: &Shown, place: Option<f64>) -> Option<Vec<u8>> {
    let digits = control.find(|c: char| c.is_ascii_digit())?;
    let (kind, rest) = control.split_at(digits);
    let (channel, number) = rest.split_once('.').unwrap_or((rest, "0"));
    let channel = channel.parse::<u8>().ok()?.checked_sub(1)?;
    let number: u8 = number.parse().ok()?;
    let place = at(place.unwrap_or(0.0));
    let on = if *what == Shown::On(true) { 127 } else { 0 };
    Some(match kind {
        // One that switches is lit, or not.
        "cc" if matches!(what, Shown::On(_)) => vec![0xb0 | channel, number, on],
        "cc" => vec![0xb0 | channel, number, (place >> 7) as u8],
        "bend" => vec![0xe0 | channel, (place & 0x7f) as u8, (place >> 7) as u8],
        "note" => vec![0x90 | channel, number, on],
        _ => return None,
    })
}

/// What tells a surface on `wire`, not Mackie Control's, that `control`
/// shows `what`; a fader's or knob's `place` is from 0 to 1.
pub fn say(wire: Wire, control: &str, what: &Shown, place: Option<f64>) -> Vec<Vec<u8>> {
    match wire {
        // The host's own, through the surface's shadow.
        Wire::Mackie => Vec::new(),
        Wire::Midi => to_midi(control, what, place).into_iter().collect(),
        Wire::Osc => {
            let arguments = vec![match (what, place) {
                (Shown::On(on), _) => Argument::Number(f64::from(u8::from(*on))),
                (_, Some(place)) if matches!(on_strip(control), Some(("vpot", _))) => Argument::Number(place * 2.0 - 1.0),
                (_, Some(place)) => Argument::Number(place),
                (Shown::Text(text), None) => Argument::Text(text.clone()),
                (Shown::Number(gain), None) => Argument::Text(crate::decibels(*gain)),
                (Shown::Live | Shown::Nothing, None) => Argument::Text(String::new()),
            }];
            vec![osc::encode(&Message {
                address: address(control),
                arguments,
            })]
        }
        Wire::Hui => match (on_strip(control), what) {
            (Some(("fader", strip)), _) => hui::encode_fader(strip, at(place.unwrap_or(0.0))).into(),
            (Some(("vpot", strip)), _) => {
                let ring = place.map_or(0, |place| mcu::pan_to_ring(place * 2.0 - 1.0));
                vec![hui::encode_ring(strip, RingMode::BoostCut, ring)]
            }
            (Some(("name", strip)), Shown::Text(name)) => vec![hui::encode_name(strip, name)],
            (Some(("name", strip)), _) => vec![hui::encode_name(strip, "")],
            _ => match hui::switch(control) {
                Some(switch) => hui::encode_light(switch, *what == Shown::On(true)).into(),
                None => Vec::new(),
            },
        },
    }
}

/// What tells a surface on `wire`, not Mackie Control's, strip `strip`'s
/// peak now (1 is full scale).
pub fn meter(wire: Wire, strip: u8, peak: f64) -> Vec<Vec<u8>> {
    match wire {
        Wire::Hui => hui::encode_meter(strip, crate::decibels_of(peak)).into(),
        Wire::Osc => vec![osc::encode(&Message {
            address: address(&strip_name("meter", strip)),
            arguments: vec![Argument::Number(peak)],
        })],
        Wire::Mackie | Wire::Midi => Vec::new(),
    }
}

fn strip_name(kind: &str, strip: u8) -> String {
    format!("{kind}{}", strip + 1)
}

/// A named button's control id.
pub(crate) fn button_name(button: Button) -> Option<String> {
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
        Button::Flip => "flip".into(),
        Button::Undo => "undo".into(),
        Button::Save => "save".into(),
        Button::SoloGlobal => "solo_global".into(),
        Button::AutoTrim => "auto_trim".into(),
        Button::AutoRead => "auto_read".into(),
        Button::AutoTouch => "auto_touch".into(),
        Button::AutoLatch => "auto_latch".into(),
        Button::AutoWrite => "auto_write".into(),
        Button::AutoGroup => "auto_group".into(),
        Button::Assign(key) => match key {
            AssignKey::Track => "assign_track",
            AssignKey::Send => "assign_send",
            AssignKey::Pan => "assign_pan",
            AssignKey::Plugin => "assign_plugin",
            AssignKey::Eq => "assign_eq",
            AssignKey::Inst => "assign_instrument",
        }
        .into(),
        Button::GlobalView => "global_view".into(),
        Button::NameValue => "name_value".into(),
        Button::SmpteBeats => "smpte_beats".into(),
        Button::Function(key) => format!("function_{}", key + 1),
        Button::Cancel => "cancel".into(),
        Button::Enter => "enter".into(),
        Button::Marker => "marker".into(),
        Button::Nudge => "nudge".into(),
        Button::Cycle => "cycle".into(),
        Button::Drop => "drop".into(),
        Button::Replace => "replace".into(),
        Button::Click => "click".into(),
        Button::Up => "up".into(),
        Button::Down => "down".into(),
        Button::Left => "left".into(),
        Button::Right => "right".into(),
        Button::Zoom => "zoom".into(),
        Button::Scrub => "scrub".into(),
        Button::Other(_) => return None,
    })
}

/// The gesture a message from a Mackie Control surface is, if it's one.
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
        SurfaceInput::FaderTouch { strip, touched } => Gesture::Touched {
            control: if usize::from(strip) < mcu::STRIPS {
                strip_name("fader", strip)
            } else {
                "master".into()
            },
            touched,
        },
        SurfaceInput::VPot { strip, delta } => Gesture::Turned {
            control: strip_name("vpot", strip),
            detents: delta,
        },
        SurfaceInput::Button { button, pressed } => Gesture::Pressed {
            control: button_name(button)?,
            pressed,
        },
        SurfaceInput::VPotPress { strip, pressed } => Gesture::Pressed {
            control: strip_name("press", strip),
            pressed,
        },
        SurfaceInput::Jog { delta } => Gesture::Turned {
            control: "jog".into(),
            detents: delta,
        },
    })
}

/// A strip control's kind and strip (0 to 7) from its id: `mute3` is
/// (`mute`, 2).
pub fn on_strip(control: &str) -> Option<(&str, u8)> {
    // `function_3` is no strip's.
    let at = control
        .find(|c: char| c.is_ascii_digit())
        .filter(|at| !control[..*at].ends_with('_'))?;
    let strip: u8 = control[at..].parse().ok()?;
    (1..=8).contains(&strip).then(|| (&control[..at], strip - 1))
}

/// The button whose light a control id is.
pub fn light(control: &str) -> Option<Button> {
    // layout:allow(static) the surface's own button names, worked out once and never changed
    static NAMED: LazyLock<BTreeMap<String, Button>> = LazyLock::new(|| {
        let pressed = |note| match mcu::decode(&[0x90, note, 0x7f])? {
            SurfaceInput::Button { button, .. } => Some((button_name(button)?, button)),
            _ => None,
        };
        (0..0x80).filter_map(pressed).collect()
    });
    NAMED.get(control).copied()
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
        assert_eq!(
            gesture(&[0x90, 0x68, 0x7f]),
            Some(Gesture::Touched {
                control: "fader1".into(),
                touched: true
            })
        );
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
        assert_eq!(
            (light("play"), light("function_3"), light("fader1")),
            (Some(Button::Play), Some(Button::Function(2)), None)
        );
    }
}
