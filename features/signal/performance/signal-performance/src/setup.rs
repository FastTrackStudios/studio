//! The rig's setup: which interface and channels it plays through, and the
//! MIDI controller whose switches press the profile's footswitches.

use alloc::{borrow::ToOwned, collections::BTreeMap, format, string::String, vec, vec::Vec};

use serde::{Deserialize, Serialize};

use crate::SWITCHES;

/// What an interface offers: the choices a rig's settings are made from.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Interface {
    pub name: String,
    /// Each input's label and kind (`Inst`, `Line`, `Mic/Line`).
    pub inputs: Vec<(String, String)>,
    pub outputs: Vec<String>,
    pub phones: Vec<String>,
    pub rates: Vec<u32>,
    pub buffers: Vec<u32>,
    /// The converters' round trip, in milliseconds.
    pub converter_ms: f64,
}

/// The interfaces Setup knows.
#[must_use]
pub fn interfaces() -> Vec<Interface> {
    let strings = |items: &[&str]| items.iter().map(|&s| s.to_owned()).collect::<Vec<_>>();
    let inputs = |items: &[(&str, &str)]| items.iter().map(|&(l, k)| (l.to_owned(), k.to_owned())).collect();
    let lines = |n: u16| (1..=n).map(|i| (format!("Input {i}"), "Line".to_owned())).collect();
    vec![
        Interface {
            name: "Arturia MiniFuse 4".into(),
            inputs: inputs(&[("Input 1", "Inst"), ("Input 2", "Inst"), ("Input 3", "Line"), ("Input 4", "Line")]),
            outputs: strings(&["Outputs 1–2", "Outputs 3–4"]),
            phones: strings(&["Phones 1", "Phones 2"]),
            rates: vec![44_100, 48_000, 88_200, 96_000, 192_000],
            buffers: vec![32, 64, 128, 256, 512, 1024],
            converter_ms: 1.9,
        },
        Interface {
            name: "Focusrite Scarlett 2i2".into(),
            inputs: inputs(&[("Input 1", "Inst"), ("Input 2", "Inst")]),
            outputs: strings(&["Outputs 1–2"]),
            phones: strings(&["Phones"]),
            rates: vec![44_100, 48_000, 88_200, 96_000, 176_400, 192_000],
            buffers: vec![16, 32, 64, 128, 256, 512, 1024],
            converter_ms: 1.4,
        },
        Interface {
            name: "Built-in".into(),
            inputs: inputs(&[("Microphone", "Mic/Line")]),
            outputs: strings(&["Speakers"]),
            phones: strings(&["Headphones"]),
            rates: vec![44_100, 48_000],
            buffers: vec![128, 256, 512, 1024],
            converter_ms: 4.0,
        },
        // The owner's, from old rig-setups.json; channel counts and
        // converter latency approximate.
        Interface {
            name: "Galaxy32".into(),
            inputs: lines(32),
            outputs: (0..16).map(|p| format!("Outputs {}–{}", 2 * p + 1, 2 * p + 2)).collect(),
            phones: Vec::new(),
            rates: vec![44_100, 48_000, 88_200, 96_000],
            buffers: vec![32, 64, 128, 256, 512, 1024],
            converter_ms: 1.5,
        },
        // The owner's, from old rig-setups.json; channel counts and
        // converter latency approximate.
        Interface {
            name: "Universal Audio Thunderbolt".into(),
            inputs: lines(8),
            outputs: strings(&["Outputs 1–2", "Outputs 3–4"]),
            phones: strings(&["Phones"]),
            rates: vec![44_100, 48_000, 88_200, 96_000, 176_400, 192_000],
            buffers: vec![32, 64, 128, 256, 512, 1024],
            converter_ms: 1.5,
        },
    ]
}

/// One way to play: an interface and how the rig uses it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RigSetup {
    pub name: String,
    /// Part of the CoreAudio device name, any case.
    pub device: String,
    /// 0-based.
    pub input_channel: u16,
    /// 0-based, left and right.
    pub output_channels: (u16, u16),
    /// Hz; 0 is the device's own.
    pub rate: u32,
    /// Frames.
    pub buffer: u32,
    pub house_db: f32,
    pub direct_monitor: bool,
    pub trim_db: f32,
    pub peak_dbfs: f32,
    /// A second pair of outputs playing the same (an interface's mains
    /// beside its phones' pair), 0-based; none: the one pair.
    pub mirror: Option<(u16, u16)>,
    /// Part of the name of the MIDI port the rig is played from, any case;
    /// empty: every keyboard plugged in.
    pub keyboard: String,
}

impl Default for RigSetup {
    fn default() -> Self {
        Self {
            name: String::new(),
            device: String::new(),
            input_channel: 0,
            output_channels: (0, 1),
            rate: 0,
            buffer: 128,
            house_db: 0.0,
            direct_monitor: false,
            trim_db: 0.0,
            peak_dbfs: -15.0,
            mirror: None,
            keyboard: String::new(),
        }
    }
}

impl RigSetup {
    /// Round-trip latency: a buffer in and one out, plus the converters'.
    /// A rate of 0 counts as 48 kHz.
    #[must_use]
    pub fn latency_ms(&self, converter_ms: f64) -> f64 {
        let rate = if self.rate == 0 { 48_000 } else { self.rate };
        2.0 * f64::from(self.buffer) * 1000.0 / f64::from(rate) + converter_ms
    }
}

/// A MIDI controller and what its messages press.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Controller {
    /// Part of the MIDI port's name.
    pub port: String,
    /// 1–16, or 0 for any.
    pub channel: u8,
    pub bindings: Vec<Binding>,
}

/// A message that presses footswitch `switch` (0..5), on the hold row when `hold`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    pub trigger: Trigger,
    pub switch: usize,
    #[serde(default)]
    pub hold: bool,
}

/// The MIDI message a binding answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trigger {
    /// Pressed at a value of 64 or more; at any value when `any` (a
    /// footswitch sending one message a press, its value alternating: old
    /// Signal's `ButtonAny`).
    ControlChange {
        cc: u8,
        #[serde(default)]
        any: bool,
    },
    /// Pressed by a note-on with a velocity above 0.
    Note { note: u8 },
}

impl Controller {
    /// The footswitch (switch, hold) raw MIDI `message` presses, if any.
    /// `channel` is the controller's setting (0 any, else 1–16).
    #[must_use]
    pub fn pressed(&self, channel: u8, message: &[u8]) -> Option<(usize, bool)> {
        let [status, data, value, ..] = *message else { return None };
        if channel != 0 && status & 0x0F != channel.wrapping_sub(1) {
            return None;
        }
        let answers = |trigger: &Trigger| match (status & 0xF0, trigger) {
            (0xB0, Trigger::ControlChange { cc, any }) => *cc == data && (*any || value >= 64),
            (0x90, Trigger::Note { note }) => *note == data && value > 0,
            _ => false,
        };
        self.bindings
            .iter()
            .find(|b| answers(&b.trigger) && b.switch < SWITCHES)
            .map(|b| (b.switch, b.hold))
    }
}

/// The rigs this machine plays through, the one in use, and the controller.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Setup {
    pub rigs: Vec<RigSetup>,
    #[serde(default)]
    pub rig_index: usize,
    #[serde(default)]
    pub controller: Option<Controller>,
    /// The MIDI inputs switched by hand, by name, and whether the rig is
    /// played from each; the others are by their names.
    #[serde(default)]
    pub ports: BTreeMap<String, bool>,
}

impl Setup {
    /// The rig to play through with `plugged_in` there: the one chosen when
    /// its interface is, else the first whose is, else the chosen one anyway.
    /// `is` says whether an interface's name is the one a rig names.
    #[must_use]
    pub fn chosen(&self, plugged_in: &[String], is: impl Fn(&str, &str) -> bool) -> Option<&RigSetup> {
        let there = |rig: &&RigSetup| plugged_in.iter().any(|name| is(name, &rig.device));
        let chosen = self.rigs.get(self.rig_index);
        chosen.filter(there).or_else(|| self.rigs.iter().find(there)).or(chosen)
    }

    /// `interface` chosen: its rig as it was last set, else a new one on its
    /// first input and outputs. The others stay.
    pub fn play_through(&mut self, interface: &str, is: impl Fn(&str, &str) -> bool) {
        let on_it = |rig: &RigSetup| !rig.device.trim().is_empty() && is(interface, &rig.device);
        if self.rigs.get(self.rig_index).is_some_and(on_it) {
            return;
        }
        self.rig_index = self.rigs.iter().position(on_it).unwrap_or_else(|| {
            self.rigs.push(RigSetup {
                name: interface.to_owned(),
                device: interface.to_owned(),
                ..RigSetup::default()
            });
            self.rigs.len() - 1
        });
    }
}

/// The owner's rigs and his Graviton M1. CC 101–105 come from his old
/// midi-config.json (`fts.signal.load_variant.N` bound to CC 101..).
#[must_use]
pub fn owners_default() -> Setup {
    let rig = |name: &str, device: &str, input_channel| RigSetup {
        name: name.into(),
        device: device.into(),
        input_channel,
        output_channels: (0, 1),
        rate: 48_000,
        buffer: 128,
        ..RigSetup::default()
    };
    Setup {
        rigs: vec![
            rig("Galaxy32", "Galaxy32", 4),
            rig("UA Thunderbolt", "Universal Audio Thunderbolt", 0),
            // On this laptop on gig day: the bass in Input 1 (Inst).
            rig("MiniFuse 4", "MiniFuse 4", 0),
        ],
        rig_index: 0,
        ports: BTreeMap::new(),
        controller: Some(Controller {
            port: "Graviton M1 USB".into(),
            channel: 0,
            // His old midi-config.json's ten (CC 101-110, any value): the
            // main row on 101-105, the hold row on 106-110.
            bindings: (0..2 * SWITCHES)
                .map(|n| Binding {
                    trigger: Trigger::ControlChange {
                        cc: 101 + u8::try_from(n).expect("ten messages"),
                        any: true,
                    },
                    switch: n % SWITCHES,
                    hold: n >= SWITCHES,
                })
                .collect(),
        }),
    }
}
