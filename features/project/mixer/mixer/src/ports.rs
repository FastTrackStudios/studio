//! Which of the computer's MIDI ports a track listens to and plays into,
//! kept by what the port is called.
//!
//! A strip numbers its MIDI input and output as REAPER does: the n-th the
//! computer lists. The list's order follows what is plugged in, so after a
//! replug, or on another machine, the number is another device's. Beside
//! the number the mixer keeps the port itself ([`MidiPort`], a track's two
//! in [`TrackPorts`]): it's found again by its id or its name
//! ([`MidiPort::find`]), and one that isn't there is missing, never
//! another device. The number alone decides only where no port is kept: a
//! session from before ports were, a REAPER project's.

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Input, MidiOutput, MixerAction, Strip, VIRTUAL_KEYBOARD};

/// A MIDI port, by what it's called: enough to find it again wherever it
/// is in the list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct MidiPort {
    /// Its id, as the computer's MIDI reports it (`in:Keystation 61`): the
    /// same when it's plugged in again.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// The name it's shown by (`Keystation 61`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

impl MidiPort {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> MidiPort {
        MidiPort {
            id: id.into(),
            name: name.into(),
        }
    }

    /// Whether it names nothing.
    #[must_use]
    pub fn is_blank(&self) -> bool {
        self.id.is_empty() && self.name.is_empty()
    }

    /// What to call it: its name, or its id where it has none.
    #[must_use]
    pub fn called(&self) -> &str {
        if self.name.is_empty() { &self.id } else { &self.name }
    }

    /// Its place in `listed`: the port with its id; else the one with its
    /// name (ids differ from one system to another), the lowest id where
    /// several have it, so the order they're listed in never decides.
    #[must_use]
    pub fn find(&self, listed: &[MidiPort]) -> Option<usize> {
        let by_id = || listed.iter().position(|port| port.id == self.id).filter(|_| !self.id.is_empty());
        let by_name = || {
            let named = listed
                .iter()
                .enumerate()
                .filter(|(_, port)| !self.name.is_empty() && port.name == self.name);
            named.min_by(|(_, a), (_, b)| a.id.cmp(&b.id)).map(|(at, _)| at)
        };
        by_id().or_else(by_name)
    }
}

/// The ports a track's MIDI input and output are, each beside the number
/// its strip has; none where the strip has no number, or only a number.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TrackPorts {
    #[serde(default, rename = "midi_input_port", skip_serializing_if = "Option::is_none")]
    pub input: Option<MidiPort>,
    #[serde(default, rename = "midi_output_port", skip_serializing_if = "Option::is_none")]
    pub output: Option<MidiPort>,
}

/// A track with no port kept.
pub(crate) static NO_PORTS: TrackPorts = TrackPorts { input: None, output: None };

impl TrackPorts {
    /// These ports as `strip` can have them: an input's only beside a
    /// device's number (not every input, nor the virtual keyboard), an
    /// output's only beside an output, and none that name nothing.
    pub(crate) fn fitting(self, strip: &Strip) -> TrackPorts {
        TrackPorts {
            input: self.input.filter(|port| !port.is_blank() && input_device(strip.input).is_some()),
            output: self.output.filter(|port| !port.is_blank() && strip.midi_output.is_some()),
        }
    }
}

/// The number of the MIDI device `input` takes, if it takes one: not every
/// input, nor the virtual keyboard (it's always there).
#[must_use]
pub fn input_device(input: Option<Input>) -> Option<u8> {
    match input {
        Some(Input::Midi { device, .. }) => device.filter(|device| *device != VIRTUAL_KEYBOARD),
        _ => None,
    }
}

/// The computer's MIDI ports now, each way in the order a strip numbers
/// them (the hardware: the virtual keyboard isn't among them).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListedPorts {
    pub inputs: Vec<MidiPort>,
    pub outputs: Vec<MidiPort>,
}

/// The port of `listed` meant by `device` and `port`: the port itself
/// where one is kept, wherever it is now; the number only where none is.
fn meant<'a>(listed: &'a [MidiPort], device: u8, port: Option<&MidiPort>) -> Option<&'a MidiPort> {
    let at = match port {
        Some(port) => port.find(listed)?,
        None => usize::from(device),
    };
    listed.get(at)
}

impl ListedPorts {
    /// The input a track numbered `device`, kept as `port`, listens to; none
    /// when it isn't there.
    #[must_use]
    pub fn input(&self, device: u8, port: Option<&MidiPort>) -> Option<&MidiPort> {
        meant(&self.inputs, device, port)
    }

    /// The output a track numbered `device`, kept as `port`, plays into;
    /// none when it isn't there.
    #[must_use]
    pub fn output(&self, device: u8, port: Option<&MidiPort>) -> Option<&MidiPort> {
        meant(&self.outputs, device, port)
    }

    /// Whether `input` takes a device (kept as `port`) that isn't there.
    #[must_use]
    pub fn misses_input(&self, input: Option<Input>, port: Option<&MidiPort>) -> bool {
        input_device(input).is_some_and(|device| self.input(device, port).is_none())
    }

    /// Whether `output` (kept as `port`) isn't there.
    #[must_use]
    pub fn misses_output(&self, output: Option<MidiOutput>, port: Option<&MidiPort>) -> bool {
        output.is_some_and(|output| self.output(output.device, port).is_none())
    }

    /// `action`, with the port listed at the number it gives beside it
    /// when it names none: what whoever knows the ports does to every
    /// action, so a track set by number alone (an agent's) keeps its
    /// device too. Any other action as it is.
    #[must_use]
    pub fn named(&self, action: MixerAction) -> MixerAction {
        match action {
            MixerAction::SetInput { id, input, port: None } => {
                let port = input_device(input).and_then(|device| self.input(device, None)).cloned();
                MixerAction::SetInput { id, input, port }
            }
            MixerAction::SetMidiOutput { id, output, port: None } => {
                let port = output.and_then(|output| self.output(output.device, None)).cloned();
                MixerAction::SetMidiOutput { id, output, port }
            }
            other => other,
        }
    }
}
