//! A track's input menu, as REAPER's: what a track records and plays
//! through from. Session's track panel and mixer strip open it; Signal can
//! too.
//!
//! ```text
//! No input
//! Mono    ▸ each of the sound card's open inputs
//! Stereo  ▸ 1/2, 3/4…
//! MIDI    ▸ All MIDI inputs ▸ All channels, Channel 1 … 16
//!           each device     ▸ …
//!           Virtual keyboard ▸ …
//! ── Monitoring: On · Off · Auto
//! ── Audio device ▸ the devices to record from
//! ```
//!
//! - [`Offered`]: what there is to choose from, asked as the menu opens.
//! - [`menu`]: the rows for a track's [`Current`] input and monitoring,
//!   each picked row's [`Choice`] beside it (in the menu's one count, a
//!   submenu's rows straight after it).
//! - [`action`]: the one action a choice sends ([`Sent`]), the value
//!   `session do` sends for it: `mixer.set_input`, `mixer.set_monitoring`,
//!   or `audio_output.choose_input` (which the window makes of
//!   [`Sent::InputDevice`]: the crate names no contract but the mixer's,
//!   so the screens using it don't rebuild with every contract).
//! - [`InputMenu`]: the menu drawn (or the platform's own), a pick sent
//!   through the window's [`Sources::run`].

use components::MenuRow;
use dioxus::prelude::*;
use mixer::{Input, MidiPort, MixerAction, Monitoring};
use track::TrackId;

/// What there is to choose from: the sound card's open input channels by
/// name (the first the engine's input 1), the computer's MIDI inputs in
/// device order (the hardware: the virtual keyboard is always there), each
/// with what the track keeps to find it again, and the devices to record
/// from, each with whether it's the one open.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Offered {
    pub channels: Vec<String>,
    pub midi: Vec<MidiPort>,
    pub devices: Vec<(String, bool)>,
}

/// A track's input (and the MIDI port kept beside its number) and
/// monitoring, as they are.
#[derive(Debug, Clone, PartialEq)]
pub struct Current {
    pub input: Option<Input>,
    pub port: Option<MidiPort>,
    pub monitoring: Monitoring,
}

/// What a row chooses.
#[derive(Debug, Clone, PartialEq)]
pub enum Choice {
    /// The track's input, or none; a MIDI device's with its port.
    Input(Option<Input>, Option<MidiPort>),
    Monitoring(Monitoring),
    /// The sound card's input device, opened by name.
    Device(String),
}

/// The menu for a track: its rows, and what each picked row chooses (none
/// for a heading, a line, a submenu), indexed as the kit's menu tells a
/// pick (`components::flatten`).
#[derive(Debug, Clone, PartialEq)]
pub struct Menu {
    pub rows: Vec<MenuRow>,
    pub choices: Vec<Option<Choice>>,
}

impl Menu {
    /// What picking row `n` chooses.
    #[must_use]
    pub fn choice(&self, n: usize) -> Option<&Choice> {
        self.choices.get(n).and_then(Option::as_ref)
    }
}

/// A row before it's numbered.
enum Entry {
    Pick { label: String, checked: bool, choice: Choice },
    Dim(String),
    Heading(String),
    Separator,
    Sub(String, Vec<Entry>),
}

/// `entries` as the kit's rows, and each one's choice in the same count.
fn lay(entries: Vec<Entry>, choices: &mut Vec<Option<Choice>>) -> Vec<MenuRow> {
    entries
        .into_iter()
        .map(|entry| match entry {
            Entry::Pick { label, checked, choice } => {
                choices.push(Some(choice));
                MenuRow::item(label, checked)
            }
            Entry::Dim(label) => {
                choices.push(None);
                MenuRow::Item {
                    label,
                    checked: false,
                    enabled: false,
                }
            }
            Entry::Heading(label) => {
                choices.push(None);
                MenuRow::Heading(label)
            }
            Entry::Separator => {
                choices.push(None);
                MenuRow::Separator
            }
            Entry::Sub(label, inside) => {
                choices.push(None);
                let rows = lay(inside, choices);
                MenuRow::submenu(label, rows)
            }
        })
        .collect()
}

/// An input's own row: ticked when it's the track's.
fn pick(label: impl Into<String>, input: Option<Input>, current: &Current) -> Entry {
    Entry::Pick {
        label: label.into(),
        checked: current.input == input,
        choice: Choice::Input(input, None),
    }
}

/// A MIDI device's channels (`device` none: every input): all of them,
/// then each of the sixteen.
fn channels(device: Option<u8>, current: &Current) -> Vec<Entry> {
    let midi = |channel| Some(Input::Midi { device, channel });
    std::iter::once(pick("All channels", midi(None), current))
        .chain((1..=16).map(|channel| pick(format!("Channel {channel}"), midi(Some(channel)), current)))
        .collect()
}

/// The rows of the MIDI device numbered `device`, `port`: its channels,
/// the track's ticked when it's `here` that the track listens to (its own
/// port, whatever number it had when it was picked).
fn device_channels(device: u8, port: &MidiPort, here: bool, current: &Current) -> Vec<Entry> {
    let on = match current.input {
        Some(Input::Midi { channel, .. }) if here => Some(channel),
        _ => None,
    };
    let row = |label: String, channel: Option<u8>| Entry::Pick {
        label,
        checked: on == Some(channel),
        choice: Choice::Input(
            Some(Input::Midi {
                device: Some(device),
                channel,
            }),
            Some(port.clone()),
        ),
    };
    std::iter::once(row("All channels".into(), None))
        .chain((1..=16).map(|channel| row(format!("Channel {channel}"), Some(channel))))
        .collect()
}

/// The sound card's open inputs one by one, by the name the card gives
/// each (`Input 3` when it gives none).
fn mono(offered: &Offered, current: &Current) -> Vec<Entry> {
    offered
        .channels
        .iter()
        .enumerate()
        .map(|(channel, name)| {
            let channel = u32::try_from(channel).expect("a sound card has fewer than 2^32 inputs");
            let label = if name.trim().is_empty() {
                format!("Input {}", channel + 1)
            } else {
                name.clone()
            };
            pick(label, Some(Input::Audio { channel }), current)
        })
        .collect()
}

/// The pairs of the open inputs, 1/2, 3/4…, as far as both are open.
fn stereo(offered: &Offered, current: &Current) -> Vec<Entry> {
    (0..offered.channels.len() / 2)
        .map(|pair| {
            let channel = u32::try_from(2 * pair).expect("a sound card has fewer than 2^32 inputs");
            pick(format!("{}/{}", channel + 1, channel + 2), Some(Input::Stereo { channel }), current)
        })
        .collect()
}

/// A submenu of `entries`, or a dim row saying there's nothing.
fn sub_or(label: &str, entries: Vec<Entry>, none: &str) -> Entry {
    if entries.is_empty() {
        Entry::Dim(format!("{label}: {none}"))
    } else {
        Entry::Sub(label.to_owned(), entries)
    }
}

/// The menu for a track whose input and monitoring are `current`, from
/// what's `offered`.
#[must_use]
pub fn menu(offered: &Offered, current: &Current) -> Menu {
    // Which device the track listens to: its port where it is now, else
    // (a track with a number alone) the one at the number.
    let taken = mixer::input_device(current.input);
    let here = taken.and_then(|device| match &current.port {
        Some(port) => port.find(&offered.midi),
        None => Some(usize::from(device)).filter(|n| *n < offered.midi.len()),
    });
    let devices = offered.midi.iter().enumerate().filter_map(|(n, port)| {
        // A device REAPER can number: below the keyboard's own.
        let device = u8::try_from(n).ok().filter(|n| *n < mixer::VIRTUAL_KEYBOARD)?;
        Some(Entry::Sub(
            port.called().to_owned(),
            device_channels(device, port, here == Some(n), current),
        ))
    });
    // The track's own device, unplugged: said, as nothing else is ticked.
    let missing = taken.filter(|_| here.is_none()).map(|device| {
        let name = current
            .port
            .as_ref()
            .map_or_else(|| format!("MIDI {device}"), |port| port.called().to_owned());
        Entry::Dim(format!("{name}: not connected"))
    });
    let midi: Vec<Entry> = std::iter::once(Entry::Sub("All MIDI inputs".into(), channels(None, current)))
        .chain(missing)
        .chain(devices)
        .chain(std::iter::once(Entry::Sub(
            "Virtual keyboard".into(),
            channels(Some(mixer::VIRTUAL_KEYBOARD), current),
        )))
        .collect();
    let monitored = |label: &str, monitoring| Entry::Pick {
        label: label.into(),
        checked: current.monitoring == monitoring,
        choice: Choice::Monitoring(monitoring),
    };
    let mut entries = vec![
        pick("No input", None, current),
        sub_or("Mono", mono(offered, current), "no inputs open"),
        sub_or("Stereo", stereo(offered, current), "no pairs open"),
        Entry::Sub("MIDI".into(), midi),
        Entry::Separator,
        Entry::Heading("Monitoring".into()),
        monitored("On", Monitoring::On),
        monitored("Off", Monitoring::Off),
        monitored("Auto (not while playing)", Monitoring::Auto),
    ];
    if !offered.devices.is_empty() {
        let devices = offered
            .devices
            .iter()
            .map(|(device, open)| Entry::Pick {
                label: device.clone(),
                checked: *open,
                choice: Choice::Device(device.clone()),
            })
            .collect();
        entries.extend([Entry::Separator, Entry::Sub("Audio device".into(), devices)]);
    }
    let mut choices = Vec::new();
    let rows = lay(entries, &mut choices);
    Menu { rows, choices }
}

/// The action a choice sends.
#[derive(Debug, Clone, PartialEq)]
pub enum Sent {
    /// `mixer.set_input` or `mixer.set_monitoring`.
    Mixer(MixerAction),
    /// `audio_output.choose_input {input_device}`: the sound card's input
    /// device, by name.
    InputDevice(String),
}

/// The one action `choice` sends for track `track`: what the menu runs,
/// and what an agent sends with `session do` to do the same.
#[must_use]
pub fn action(track: TrackId, choice: &Choice) -> Sent {
    match choice {
        Choice::Input(input, port) => Sent::Mixer(MixerAction::SetInput {
            id: track,
            input: *input,
            port: port.clone(),
        }),
        Choice::Monitoring(monitoring) => Sent::Mixer(MixerAction::SetMonitoring {
            id: track,
            monitoring: *monitoring,
        }),
        Choice::Device(device) => Sent::InputDevice(device.clone()),
    }
}

/// What the window gives the menu: what there is to choose from, asked as
/// it opens, and where its actions are run. Without one the menu offers
/// only what needs no device (no input, MIDI, monitoring) and a pick is
/// dropped, said in the log.
#[derive(Clone, Copy)]
pub struct Sources {
    pub offered: Callback<(), Offered>,
    pub monitor: Callback<TrackId, Option<String>>,
    pub run: Callback<Sent>,
}

/// A track's input menu at `left`, `top` (px, in the layer it's drawn
/// in), at least `width` wide: a pick sends its [`action`], then
/// `onchosen` is told the menu shut (picked or not).
#[component]
pub fn InputMenu(
    track: TrackId,
    input: Option<Input>,
    #[props(default)] port: Option<MidiPort>,
    monitoring: Monitoring,
    left: f32,
    top: f32,
    #[props(default = 220.0)] width: f32,
    /// The layer's width and height, when the menu has to be whole in it.
    #[props(default)]
    room: Option<(f64, f64)>,
    onchosen: EventHandler<()>,
) -> Element {
    let sources = try_use_context::<Sources>();
    let offered = sources.map(|sources| sources.offered.call(())).unwrap_or_default();
    let menu = menu(&offered, &Current { input, port, monitoring });
    let mut rows = menu.rows.clone();
    if let Some(label) = sources.and_then(|source| source.monitor.call(track)) {
        rows.push(MenuRow::Heading(label));
    }
    rsx! {
        div { "data-input-menu": "{track.0}", style: "display:contents;",
            components::Menu {
                rows,
                left: f64::from(left),
                top: f64::from(top),
                width: f64::from(width.max(200.0)),
                room,
                on_pick: move |n: usize| {
                    let Some(choice) = menu.choice(n) else { return };
                    match sources {
                        Some(sources) => sources.run.call(action(track, choice)),
                        None => tracing::warn!(?choice, "input menu: picked with no window to run it"),
                    }
                },
                on_close: move |()| onchosen.call(()),
            }
        }
    }
}

#[cfg(test)]
mod tests;
