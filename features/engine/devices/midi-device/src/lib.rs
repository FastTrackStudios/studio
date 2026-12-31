//! The MIDI device contract: the ports a computer has, which come and go,
//! and how each is used. Shaped like `audio-device`: values and their
//! rules here, the service every implementation keeps
//! (`midi-device-conformance`), a fake for tests (`midi-device-fake`).
//!
//! - [`PortInfo`], [`PortId`], [`Direction`]: a port as a backend reports
//!   it (old Studio's `midi` crate, `proto/port.rs` at `6985ad98f`).
//!   [`PortSelector`] and [`PortSelector::matches`]: the one rule for
//!   choosing ports by name, as every old backend applied it.
//! - [`InputSettings`]: whether an input is used, which channels it lets
//!   through ([`Channels`]), the channel it maps them to, and whether its
//!   clock and transport messages are followed.
//!   [`InputSettings::pass`] is that rule on one message.
//!   [`OutputSettings`]: whether an output is used, and whether the engine
//!   sends it clock and transport.
//! - [`MidiState`]: the ports present now and every port's settings,
//!   kept by id while it's unplugged, so a device plugged back in comes
//!   back as it was. [`MidiState::plugged`]/[`unplugged`] follow the
//!   hardware; [`MidiDeviceAction`] and [`MidiState::apply`]: what anyone
//!   can change, and when it's refused.
//! - [`VIRTUAL_KEYBOARD`]: the input a program plays notes into
//!   ([`MidiDeviceAction::VirtualNote`]), listed beside the hardware and
//!   routed, monitored and recorded like a device. [`MidiState::device`]
//!   numbers the hardware alone, as REAPER numbers its devices.
//! - [`MidiDevice`]: the service.
//!
//! [`unplugged`]: MidiState::unplugged
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{collections::BTreeMap, string::String, vec::Vec};

use midi::MidiEvent;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A port's identifier, as its backend reports it: stable while it's
/// plugged in, and across replugging where the backend can manage it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct PortId(pub String);

impl From<&str> for PortId {
    fn from(id: &str) -> PortId {
        PortId(id.into())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Input,
    Output,
}

/// A port, as the backend reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PortInfo {
    pub id: PortId,
    pub name: String,
    pub direction: Direction,
    /// Made by the backend for others to connect to, rather than a device's.
    #[serde(default)]
    pub virtual_port: bool,
}

/// The software input notes are played into ([`MidiDeviceAction::VirtualNote`]):
/// a play surface's, an agent's. Its port id; listed beside the hardware
/// as [`PortInfo::virtual_keyboard`], on until it's turned off.
pub const VIRTUAL_KEYBOARD: &str = "in:Virtual keyboard";

impl PortInfo {
    /// The virtual keyboard as a port: an input the backend makes itself.
    pub fn virtual_keyboard() -> PortInfo {
        PortInfo {
            id: PortId(VIRTUAL_KEYBOARD.into()),
            name: "Virtual keyboard".into(),
            direction: Direction::Input,
            virtual_port: true,
        }
    }

    /// Whether it's the virtual keyboard.
    pub fn is_virtual_keyboard(&self) -> bool {
        self.id.0 == VIRTUAL_KEYBOARD
    }

    pub fn input(id: &str, name: &str) -> PortInfo {
        PortInfo {
            id: id.into(),
            name: name.into(),
            direction: Direction::Input,
            virtual_port: false,
        }
    }

    pub fn output(id: &str, name: &str) -> PortInfo {
        PortInfo {
            direction: Direction::Output,
            ..PortInfo::input(id, name)
        }
    }
}

/// How ports are chosen by name: what a rig preset stores.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PortSelector {
    /// The backend's default port.
    Default,
    /// The port with exactly this id.
    Id(PortId),
    /// Every port whose name contains this, in any case.
    NameContains(String),
    /// Every port.
    All,
    /// A port the backend makes with this name, for others to connect to.
    Virtual(String),
}

impl PortSelector {
    /// Whether this selects the existing port called `port`: everything for
    /// `All` and `Default`, the whole id for `Id`, a case-insensitive part
    /// for `NameContains` (an empty one is everything), nothing for
    /// `Virtual` (it names a port to make, not one to find). Old Studio's
    /// `PortSelector::matches`, kept as it was.
    pub fn matches(&self, port: &str) -> bool {
        match self {
            PortSelector::All | PortSelector::Default => true,
            PortSelector::Id(PortId(id)) => port == id,
            PortSelector::NameContains(part) => part.is_empty() || contains_ignoring_case(port, part),
            PortSelector::Virtual(_) => false,
        }
    }
}

fn contains_ignoring_case(text: &str, part: &str) -> bool {
    let (text, part): (Vec<char>, Vec<char>) = (
        text.chars().flat_map(char::to_lowercase).collect(),
        part.chars().flat_map(char::to_lowercase).collect(),
    );
    text.windows(part.len()).any(|window| window == part.as_slice())
}

/// A set of the sixteen MIDI channels, numbered 1 to 16.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Channels(pub u16);

impl Channels {
    pub const ALL: Channels = Channels(u16::MAX);
    pub const NONE: Channels = Channels(0);

    /// Just `channel` (1 to 16), or why not.
    pub fn only(channel: u8) -> Result<Channels, MidiDeviceError> {
        check_channel(channel)?;
        Ok(Channels(1 << (channel - 1)))
    }

    /// Whether `channel` (1 to 16) is in the set.
    pub fn has(self, channel: u8) -> bool {
        (1..=16).contains(&channel) && self.0 & (1 << (channel - 1)) != 0
    }
}

impl Default for Channels {
    fn default() -> Channels {
        Channels::ALL
    }
}

fn check_channel(channel: u8) -> Result<(), MidiDeviceError> {
    if (1..=16).contains(&channel) {
        Ok(())
    } else {
        Err(MidiDeviceError::BadChannel { channel })
    }
}

/// How an input is used. New inputs are off, as REAPER has them, with every
/// channel let through and nothing mapped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct InputSettings {
    #[serde(default)]
    pub enabled: bool,
    /// The channels it lets through. System messages have no channel.
    #[serde(default)]
    pub channels: Channels,
    /// The channel (1 to 16) everything let through is moved to, or none.
    #[serde(default)]
    pub map_to: Option<u8>,
    /// Follow its MIDI clock (`F8`).
    #[serde(default)]
    pub clock: bool,
    /// Follow its start, continue, stop and song position (`FA FB FC F2`).
    #[serde(default)]
    pub transport: bool,
}

/// How an output is used. New outputs are off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OutputSettings {
    #[serde(default)]
    pub enabled: bool,
    /// The engine sends it MIDI clock.
    #[serde(default)]
    pub clock: bool,
    /// The engine sends it start, continue, stop and song position.
    #[serde(default)]
    pub transport: bool,
    /// How long before a set's next song its patches are sent, ms: what
    /// the synth takes to load one. 0: with the song.
    #[serde(default = "patch_lead")]
    pub patch_lead_ms: u16,
}

impl Default for OutputSettings {
    fn default() -> OutputSettings {
        OutputSettings {
            enabled: false,
            clock: false,
            transport: false,
            patch_lead_ms: patch_lead(),
        }
    }
}

fn patch_lead() -> u16 {
    200
}

/// The longest a song's patches go ahead of it, ms: the set opens its next
/// song little sooner than that.
pub const MOST_PATCH_LEAD_MS: u16 = 600;

/// What a message is, for the input rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageKind {
    /// A note, a controller, a program, pressure, a pitch bend: on a channel 1–16.
    Channel(u8),
    Clock,
    Transport,
    /// Any other system message (active sensing, reset, a time code…).
    System,
}

impl MessageKind {
    pub fn of(status: u8) -> MessageKind {
        match status {
            0x80..=0xef => MessageKind::Channel((status & 0x0f) + 1),
            0xf8 => MessageKind::Clock,
            0xf2 | 0xfa | 0xfb | 0xfc => MessageKind::Transport,
            _ => MessageKind::System,
        }
    }
}

impl InputSettings {
    /// What becomes of `event` coming in here: nothing while the input is
    /// off, nothing on a channel it doesn't let through, moved to
    /// [`map_to`](Self::map_to) if it's set; clock and transport only when
    /// followed. The audio thread's rule: no allocation.
    pub fn pass(&self, event: MidiEvent) -> Option<MidiEvent> {
        if !self.enabled {
            return None;
        }
        let [status, data1, data2] = event.bytes;
        match MessageKind::of(status) {
            MessageKind::Channel(channel) if !self.channels.has(channel) => None,
            MessageKind::Channel(_) => {
                let status = match self.map_to {
                    Some(to) => (status & 0xf0) | ((to.clamp(1, 16) - 1) & 0x0f),
                    None => status,
                };
                Some(MidiEvent {
                    bytes: [status, data1, data2],
                    ..event
                })
            }
            MessageKind::Clock => self.clock.then_some(event),
            MessageKind::Transport => self.transport.then_some(event),
            MessageKind::System => Some(event),
        }
    }
}

/// The ports present now, and every port's settings (kept while it's
/// unplugged). Device state: the computer's, not the project's.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct MidiState {
    pub ports: Vec<PortInfo>,
    #[serde(default)]
    pub inputs: BTreeMap<PortId, InputSettings>,
    #[serde(default)]
    pub outputs: BTreeMap<PortId, OutputSettings>,
}

/// What anyone can change about the ports. Each names a port by id; one
/// that isn't plugged in can still be set, so a preset can be applied
/// before its devices are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum MidiDeviceAction {
    /// Use an input, or not.
    EnableInput { port: PortId, enabled: bool },
    /// The channels an input lets through.
    SetInputChannels { port: PortId, channels: Channels },
    /// Move everything an input lets through to one channel (1 to 16), or not.
    MapInputChannel {
        port: PortId,
        #[serde(default)]
        to: Option<u8>,
    },
    /// Follow an input's clock and transport, or not.
    SetInputSync { port: PortId, clock: bool, transport: bool },
    /// Use an output, or not.
    EnableOutput { port: PortId, enabled: bool },
    /// Send an output clock and transport, or not.
    SetOutputSync { port: PortId, clock: bool, transport: bool },
    /// Send an output a set's next song's patches `ms` before the song (at
    /// most [`MOST_PATCH_LEAD_MS`]).
    SetPatchLead { port: PortId, ms: u16 },
    /// Play a note into the virtual keyboard ([`VIRTUAL_KEYBOARD`]): on
    /// with its velocity (1 to 127), or off; `channel` 1 to 16. Heard by
    /// every track whose input takes the keyboard, as a device's note is.
    /// The settings don't change.
    VirtualNote {
        note: u8,
        #[serde(default = "default_velocity")]
        velocity: u8,
        #[serde(default = "first_channel")]
        channel: u8,
        on: bool,
    },
    /// Move a controller of the virtual keyboard's, as
    /// [`VirtualNote`](Self::VirtualNote) plays a note of it: `controller`
    /// and `value` 0 to 127 (64 the sustain pedal, 1 the modulation wheel).
    VirtualControl {
        controller: u8,
        value: u8,
        #[serde(default = "first_channel")]
        channel: u8,
    },
    /// Bend the virtual keyboard's notes: -8192 to 8191, 0 the middle.
    VirtualBend {
        value: i16,
        #[serde(default = "first_channel")]
        channel: u8,
    },
}

fn default_velocity() -> u8 {
    100
}

fn first_channel() -> u8 {
    1
}

/// The message [`MidiDeviceAction::VirtualNote`] plays: a note on, or a
/// note off (`0x80`, its velocity kept as the release's).
pub fn note_message(note: u8, velocity: u8, channel: u8, on: bool) -> [u8; 3] {
    let status = if on { 0x90 } else { 0x80 };
    [status | (channel.clamp(1, 16) - 1), note & 0x7f, velocity & 0x7f]
}

impl MidiDeviceAction {
    /// What the action plays into the virtual keyboard, as the port hears
    /// it; none for one that changes a setting.
    pub fn played(&self) -> Option<[u8; 3]> {
        match *self {
            MidiDeviceAction::VirtualNote {
                note,
                velocity,
                channel,
                on,
            } => Some(note_message(note, velocity, channel, on)),
            MidiDeviceAction::VirtualControl {
                controller,
                value,
                channel,
            } => Some([0xb0 | (channel.clamp(1, 16) - 1), controller & 0x7f, value & 0x7f]),
            MidiDeviceAction::VirtualBend { value, channel } => {
                // Fourteen bits, the middle at 8192, the low seven first.
                let bend = (value.clamp(-8192, 8191) + 8192).to_le_bytes();
                let bend = u16::from_le_bytes(bend);
                let [low, _] = (bend & 0x7f).to_le_bytes();
                let [high, _] = (bend >> 7).to_le_bytes();
                Some([0xe0 | (channel.clamp(1, 16) - 1), low, high])
            }
            MidiDeviceAction::EnableInput { .. }
            | MidiDeviceAction::SetInputChannels { .. }
            | MidiDeviceAction::MapInputChannel { .. }
            | MidiDeviceAction::SetInputSync { .. }
            | MidiDeviceAction::EnableOutput { .. }
            | MidiDeviceAction::SetOutputSync { .. }
            | MidiDeviceAction::SetPatchLead { .. } => None,
        }
    }
}

/// Why a MIDI device action, or a message, was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum MidiDeviceError {
    #[error("there's no MIDI port {}", port.0)]
    NoSuchPort { port: PortId },
    #[error("MIDI port {} is an {direction:?}, not the other way", port.0)]
    WrongDirection { port: PortId, direction: Direction },
    #[error("a MIDI channel is 1 to 16, not {channel}")]
    BadChannel { channel: u8 },
    #[error("a note and a velocity are 0 to 127 (a note on's velocity 1 to 127), not {value}")]
    BadNote { value: u8 },
    #[error("a controller and its value are 0 to 127, not {value}")]
    BadControl { value: u8 },
    #[error("a bend is -8192 to 8191, not {value}")]
    BadBend { value: i16 },
    #[error("MIDI port {} is off", port.0)]
    Disabled { port: PortId },
    #[error("that isn't a MIDI message: {why}")]
    NotAMessage { why: String },
    #[error("the MIDI driver said: {why}")]
    Driver { why: String },
}

impl MidiState {
    /// The port, if it's plugged in.
    pub fn port(&self, id: &PortId) -> Option<&PortInfo> {
        self.ports.iter().find(|port| port.id == *id)
    }

    /// An input's settings, plugged in or not.
    pub fn input(&self, id: &PortId) -> InputSettings {
        self.inputs.get(id).copied().unwrap_or_default()
    }

    pub fn output(&self, id: &PortId) -> OutputSettings {
        self.outputs.get(id).copied().unwrap_or_default()
    }

    /// The `n`-th device of `direction`, from 0, as REAPER numbers MIDI
    /// devices: the hardware in the order it appeared, the virtual
    /// keyboard not counted (a track names it by its own number).
    pub fn device(&self, direction: Direction, n: usize) -> Option<&PortInfo> {
        self.devices(direction).nth(n)
    }

    /// The devices of `direction` in [`device`](Self::device)'s order.
    pub fn devices(&self, direction: Direction) -> impl Iterator<Item = &PortInfo> + '_ {
        self.ports
            .iter()
            .filter(move |port| port.direction == direction && !port.is_virtual_keyboard())
    }

    /// The ports `selector` chooses, of `direction`, in the order they
    /// appeared.
    pub fn select<'a>(&'a self, selector: &'a PortSelector, direction: Direction) -> impl Iterator<Item = &'a PortInfo> + 'a {
        let default = self.ports.iter().find(|port| port.direction == direction).map(|port| &port.id);
        self.ports.iter().filter(move |port| {
            port.direction == direction
                && match selector {
                    PortSelector::Default => Some(&port.id) == default,
                    PortSelector::Id(id) => port.id == *id,
                    other => other.matches(&port.name),
                }
        })
    }

    /// After `port` appears: listed (replacing a port with its id, whose
    /// name may have changed), its settings as they were.
    pub fn plugged(&self, port: PortInfo) -> MidiState {
        let mut next = self.clone();
        match next.ports.iter_mut().find(|known| known.id == port.id) {
            Some(known) => *known = port,
            None => next.ports.push(port),
        }
        next
    }

    /// After `port` disappears: no longer listed; its settings kept.
    pub fn unplugged(&self, port: &PortId) -> Result<MidiState, MidiDeviceError> {
        let mut next = self.clone();
        let at = next
            .ports
            .iter()
            .position(|known| known.id == *port)
            .ok_or_else(|| MidiDeviceError::NoSuchPort { port: port.clone() })?;
        next.ports.remove(at);
        Ok(next)
    }

    /// The state after `action`, or why it's refused: a channel outside 1
    /// to 16, or a plugged-in port of the other direction. A port that
    /// isn't plugged in may be set.
    pub fn apply(&self, action: &MidiDeviceAction) -> Result<MidiState, MidiDeviceError> {
        let mut next = self.clone();
        match action {
            MidiDeviceAction::EnableInput { port, enabled } => next.input_mut(port)?.enabled = *enabled,
            MidiDeviceAction::SetInputChannels { port, channels } => next.input_mut(port)?.channels = *channels,
            MidiDeviceAction::MapInputChannel { port, to } => {
                if let Some(channel) = to {
                    check_channel(*channel)?;
                }
                next.input_mut(port)?.map_to = *to;
            }
            MidiDeviceAction::SetInputSync { port, clock, transport } => {
                let input = next.input_mut(port)?;
                input.clock = *clock;
                input.transport = *transport;
            }
            MidiDeviceAction::EnableOutput { port, enabled } => next.output_mut(port)?.enabled = *enabled,
            MidiDeviceAction::SetOutputSync { port, clock, transport } => {
                let output = next.output_mut(port)?;
                output.clock = *clock;
                output.transport = *transport;
            }
            MidiDeviceAction::SetPatchLead { port, ms } => {
                next.output_mut(port)?.patch_lead_ms = (*ms).min(MOST_PATCH_LEAD_MS);
            }
            MidiDeviceAction::VirtualNote {
                note,
                velocity,
                channel,
                on,
            } => {
                check_channel(*channel)?;
                if *note > 127 {
                    return Err(MidiDeviceError::BadNote { value: *note });
                }
                if *velocity > 127 || (*on && *velocity == 0) {
                    return Err(MidiDeviceError::BadNote { value: *velocity });
                }
            }
            MidiDeviceAction::VirtualControl {
                controller,
                value,
                channel,
            } => {
                check_channel(*channel)?;
                if let Some(value) = [*controller, *value].into_iter().find(|value| *value > 127) {
                    return Err(MidiDeviceError::BadControl { value });
                }
            }
            MidiDeviceAction::VirtualBend { value, channel } => {
                check_channel(*channel)?;
                if !(-8192..=8191).contains(value) {
                    return Err(MidiDeviceError::BadBend { value: *value });
                }
            }
        }
        Ok(next)
    }

    /// Whether a message may be sent to `port` now: plugged in, an output,
    /// on, and a message (a status byte first).
    pub fn check_send(&self, port: &PortId, message: &[u8]) -> Result<(), MidiDeviceError> {
        let info = self.port(port).ok_or_else(|| MidiDeviceError::NoSuchPort { port: port.clone() })?;
        if info.direction != Direction::Output {
            return Err(MidiDeviceError::WrongDirection {
                port: port.clone(),
                direction: info.direction,
            });
        }
        if !self.output(port).enabled {
            return Err(MidiDeviceError::Disabled { port: port.clone() });
        }
        match message.first() {
            Some(status) if *status >= 0x80 => Ok(()),
            Some(_) => Err(MidiDeviceError::NotAMessage {
                why: "it doesn't start with a status byte".into(),
            }),
            None => Err(MidiDeviceError::NotAMessage { why: "it's empty".into() }),
        }
    }

    fn check_direction(&self, port: &PortId, direction: Direction) -> Result<(), MidiDeviceError> {
        match self.port(port) {
            Some(info) if info.direction != direction => Err(MidiDeviceError::WrongDirection {
                port: port.clone(),
                direction: info.direction,
            }),
            Some(_) | None => Ok(()),
        }
    }

    fn input_mut(&mut self, port: &PortId) -> Result<&mut InputSettings, MidiDeviceError> {
        self.check_direction(port, Direction::Input)?;
        Ok(self.inputs.entry(port.clone()).or_default())
    }

    fn output_mut(&mut self, port: &PortId) -> Result<&mut OutputSettings, MidiDeviceError> {
        self.check_direction(port, Direction::Output)?;
        Ok(self.outputs.entry(port.clone()).or_default())
    }
}

/// The computer's MIDI ports. Messages coming in reach the engine on the
/// real-time side, through whatever the implementation hands the
/// assembly, each run through its input's [`InputSettings::pass`].
#[architect::service(fake)]
pub trait MidiDevice {
    /// What it's called, for status and logs.
    fn name(&self) -> String;

    /// The ports present now, and every port's settings.
    fn state(&self) -> MidiState;

    /// Change a port's settings, by [`MidiState::apply`]'s rule.
    fn execute(&self, action: MidiDeviceAction) -> Result<(), MidiDeviceError>;

    /// Send `message` (a whole message, status byte first) to an output
    /// now, by [`MidiState::check_send`]'s rule.
    fn send(&self, port: PortId, message: Vec<u8>) -> Result<(), MidiDeviceError>;
}

#[cfg(test)]
mod tests;
