//! The window's status icons at its title bar's right, as Signal's top
//! bar has them (`signal-live-view`'s `tablet/status.rs`): Audio, MIDI and
//! Sync, each a light in its state's colour and a press that opens its
//! panel at the window's top right.
//!
//!   Audio  green while the sound card runs clean, amber for a minute
//!          after a dropout, red with no device. Its panel is the
//!          engine's audio settings: the output device, its rate and
//!          block, the input tracks record from.
//!   MIDI   green while a MIDI input is plugged in and has been heard,
//!          grey with inputs that are quiet or with none, red when MIDI
//!          isn't open. Its panel lists the inputs.
//!   Sync   green while someone else is in the session with you, grey
//!          alone. Its panel says who is here.
//!
//! What's shown is worked out by plain functions ([`audio_tone`],
//! [`midi_tone`], [`sync_tone`]) from a [`Reading`] the window takes once
//! a second; the components only draw it.

use dioxus::prelude::*;

/// One icon's width, px: Apple's touch target, as Signal's.
pub const ICON_W: f64 = 44.0;
/// All three.
pub const WIDTH: f64 = ICON_W * 3.0;

/// How often the icons look again, ms (the devices have no signal).
const LOOK_MS: u64 = 1000;

const OK: &str = "#22c55e";
const WARN: &str = "#f59e0b";
const DOWN: &str = "#ef4444";
const QUIET: &str = "#8b9099";
const RAISED: &str = "#26292f";

/// Which panel is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Audio,
    Midi,
    Sync,
}

/// What the icons say, read from the engine and the session.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Reading {
    /// The output's name and what it's doing; empty or `null`: none.
    pub device: String,
    /// Its rate, Hz, and block, frames, once open.
    pub rate: Option<u32>,
    pub block: Option<u32>,
    /// Its gaps since the engine started, as the status bar counts them.
    pub dropouts: u64,
    pub sampler_late_reads: u64,
    /// Either grew in the last minute: the window's to say (its status bar
    /// watches them), and false in what the engine says.
    pub dropping: bool,
    /// The round trip, in then out, ms, once open.
    pub latency_ms: Option<f64>,
    /// The input's and the output's latency, ms, once open.
    pub input_ms: Option<f64>,
    pub output_ms: Option<f64>,
    /// Buffer Guard (the dual buffer): on, how far ahead, in what blocks.
    pub guard: render_ahead::RenderAhead,
    /// Whether the device playing went (unplugged): silent until it's back.
    pub lost: bool,
    /// The MIDI ports and each one's settings.
    pub ports: midi_device::MidiState,
    /// The devices it can play on, each with whether it's open.
    pub outputs: Vec<(String, bool)>,
    /// The devices tracks can record from, each with whether it's open.
    pub inputs: Vec<(String, bool)>,
    /// Whether the system lets the input be heard.
    pub input_access: audio_device::InputAccess,
    /// The MIDI inputs, and messages heard on the ports; none before they open.
    pub midi: Option<(Vec<String>, u64)>,
    /// The others in the session, by name and where they sit.
    pub others: Vec<(String, String)>,
    /// The project's seek pre-roll: whether a seek while playing waits for
    /// an instrument that plays its timeline ahead, and how long.
    pub seek_preroll: project::SeekPreroll,
    pub midi_chase: midi_item::Chase,
    pub recording: recording::RecordingSettings,
}

/// What the engine's audio is now, and the session's others.
pub fn reading(engine: &studio_engine::Engine, others: Vec<(String, String)>) -> Reading {
    use project::Project as _;
    reading_for(engine, others, &engine.project.state())
}

/// The title bar already has the window's project. Reading the engine's
/// document here instead would queue behind a durable save.
pub(crate) fn reading_for(engine: &studio_engine::Engine, others: Vec<(String, String)>, project: &project::ProjectState) -> Reading {
    let status = engine.device_status();
    let rate = status.config.map(|config| config.rate.hz());
    let frames = status.latency.input_frames + status.latency.output_frames;
    let ms = |frames: u32| rate.map(|hz| f64::from(frames) * 1000.0 / f64::from(hz));
    Reading {
        input_ms: ms(status.latency.input_frames),
        output_ms: ms(status.latency.output_frames),
        guard: engine.device_settings().render_ahead,
        lost: status.lost,
        ports: engine.midi_state(),
        device: if engine.config.heard_beside {
            "Heard in the app that opened it first".to_owned()
        } else {
            engine.device_name()
        },
        rate,
        block: status.config.map(|config| config.block_frames),
        dropouts: engine.dropouts(),
        sampler_late_reads: engine.sampler_late_reads(),
        dropping: false,
        latency_ms: rate.map(|hz| f64::from(frames) * 1000.0 / f64::from(hz)),
        // Only Settings offers a choice. Listing hardware here blocks
        // the window every second, even during playback.
        outputs: Vec::new(),
        inputs: Vec::new(),
        input_access: engine.input_access(),
        midi: engine.midi_inputs(),
        others,
        seek_preroll: project.seek_preroll,
        midi_chase: project.midi_chase,
        recording: project.recording,
    }
}

/// The audio in a line: the device, its rate and buffer, the round trip
/// and the dropouts (`Apollo x8 · 48 kHz · 128 · 5.3 ms · 0 dropouts`).
#[must_use]
pub fn stats(reading: &Reading) -> String {
    if reading.lost {
        return "Audio device gone · waiting for it".to_owned();
    }
    let (Some(rate), Some(block)) = (reading.rate, reading.block) else {
        return match reading.device.as_str() {
            "" | "null" => "No audio device".to_owned(),
            device => format!("{device} · not running"),
        };
    };
    let latency = reading.latency_ms.map_or_else(String::new, |ms| format!(" · {ms:.1} ms"));
    let dropouts = crate::status::dropouts_word(reading.dropouts);
    format!("{} · {} kHz · {block}{latency} · {dropouts}", reading.device, trim_khz(rate))
}

/// A rate in kHz as it's said: 48, 44.1.
fn trim_khz(hz: u32) -> String {
    let khz = format!("{:.1}", f64::from(hz) / 1000.0);
    khz.strip_suffix(".0").map_or(khz.clone(), str::to_owned)
}

impl AudioChange {
    /// The engine's action for it.
    #[must_use]
    pub fn action(self) -> actions::Action {
        use audio_device::OutputAction;
        use render_ahead::RenderAheadAction::SetRenderAhead;
        let output = |action: OutputAction| actions::Action::AudioOutput(action);
        match self {
            AudioChange::Output(device) => output(OutputAction::ChooseOutput {
                output_device: Some(device),
                sample_rate: None,
                buffer_size: None,
            }),
            AudioChange::Rate(hz) => output(OutputAction::ChooseOutput {
                output_device: None,
                sample_rate: Some(hz),
                buffer_size: None,
            }),
            AudioChange::Block(frames) => output(OutputAction::ChooseOutput {
                output_device: None,
                sample_rate: None,
                buffer_size: Some(frames),
            }),
            AudioChange::Input(device) => output(OutputAction::ChooseInput { input_device: device }),
            AudioChange::TestSound => output(OutputAction::PlayTestSound),
            AudioChange::AllowInput => output(OutputAction::AllowInput),
            AudioChange::Guard(on) => actions::Action::RenderAhead(SetRenderAhead {
                on: Some(on),
                depth_ms: None,
                block_frames: None,
            }),
            AudioChange::MonitorDim(db) => actions::Action::AudioOutput(audio_device::OutputAction::SetMonitor {
                dim_db: Some(db),
                mode: None,
                dim: None,
                cut: None,
                level_db: None,
                reference_db: None,
            }),
            AudioChange::GuardDepth(ms) => actions::Action::RenderAhead(SetRenderAhead {
                on: None,
                depth_ms: Some(ms),
                block_frames: None,
            }),
            AudioChange::GuardBlock(frames) => actions::Action::RenderAhead(SetRenderAhead {
                on: None,
                depth_ms: None,
                block_frames: Some(frames),
            }),
            AudioChange::Midi(action) => actions::Action::MidiDevice(action),
            AudioChange::SeekPrerollPlayback(on) => actions::Action::SeekPreroll(project::SeekPrerollAction::SetForPlayback { on }),
            AudioChange::SeekPrerollLiveInput(on) => actions::Action::SeekPreroll(project::SeekPrerollAction::SetForLiveInput { on }),
            AudioChange::Click(when) => actions::Action::Recording(recording::RecordingAction::SetClickWhen { when }),
            AudioChange::Count(on) => actions::Action::Recording(recording::RecordingAction::SetCountIn { on }),
            AudioChange::Roll(pre, on) => actions::Action::Recording(if pre {
                recording::RecordingAction::SetPreRollOn { on }
            } else {
                recording::RecordingAction::SetPostRollOn { on }
            }),
            AudioChange::Bars(pre, half) => {
                let measures = f64::from(half) / 2.;
                actions::Action::Recording(if pre {
                    recording::RecordingAction::SetPreRoll { measures }
                } else {
                    recording::RecordingAction::SetPostRoll { measures }
                })
            }
            AudioChange::Chase(what, on) => actions::Action::MidiChase(midi_item::ChaseAction::SetMidiChase { what, on }),
            AudioChange::SeekPrerollLength(ms) => actions::Action::SeekPreroll(project::SeekPrerollAction::SetLength { ms }),
        }
    }
}

/// Whether nothing is heard: offline the engine only keeps time.
fn no_device(reading: &Reading) -> bool {
    reading.lost || matches!(reading.device.as_str(), "" | "null" | "offline")
}

/// The audio light's colour.
#[must_use]
pub fn audio_tone(reading: &Reading) -> &'static str {
    if no_device(reading) {
        DOWN
    } else if reading.dropping {
        WARN
    } else {
        OK
    }
}

/// The audio light's tip.
fn audio_tip(reading: &Reading) -> String {
    let device = if no_device(reading) { "no device" } else { reading.device.as_str() };
    format!("Audio: {device}")
}

/// The MIDI light's colour.
#[must_use]
pub fn midi_tone(reading: &Reading) -> &'static str {
    match &reading.midi {
        Some((inputs, heard)) if !inputs.is_empty() && *heard > 0 => OK,
        // Quiet, or none plugged in: nothing is wrong.
        Some(_) => QUIET,
        None => DOWN,
    }
}

/// The MIDI light's tip.
fn midi_tip(reading: &Reading) -> String {
    match &reading.midi {
        None => "MIDI: not open".to_owned(),
        Some((inputs, _)) => match inputs.len() {
            0 => "MIDI: no inputs".to_owned(),
            1 => "MIDI: 1 input".to_owned(),
            n => format!("MIDI: {n} inputs"),
        },
    }
}

/// The sync light's colour.
#[must_use]
pub fn sync_tone(reading: &Reading) -> &'static str {
    if reading.others.is_empty() { QUIET } else { OK }
}

/// What a change in the audio panel asks of the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioChange {
    Output(String),
    Rate(u32),
    Block(u32),
    Input(String),
    /// The test sound, played now.
    TestSound,
    /// The system asked whether the input may be heard.
    AllowInput,
    /// Buffer Guard on or off, how far ahead (ms), its block (frames).
    Guard(bool),
    MonitorDim(i16),
    GuardDepth(u32),
    GuardBlock(u32),
    /// A MIDI port's settings.
    Midi(midi_device::MidiDeviceAction),
    /// The project's seek pre-roll: made for playback, made while live
    /// input is heard, its length (ms).
    SeekPrerollPlayback(bool),
    SeekPrerollLiveInput(bool),
    SeekPrerollLength(u32),
    Chase(midi_item::Chased, bool),
    Count(bool),
    /// When the metronome clicks round a recording.
    Click(recording::ClickWhen),
    Roll(bool, bool),
    Bars(bool, u32),
}

/// The icons in `shown`, in that order. `read` takes what's now; `open`
/// is the panel open.
#[component]
pub fn StatusIcons(read: Callback<(), Reading>, open: Signal<Option<Panel>>, shown: Vec<Panel>, on_settings: EventHandler<()>) -> Element {
    let mut now = use_signal(|| read.call(()));
    use_future(move || async move {
        loop {
            futures_timer::Delay::new(std::time::Duration::from_millis(LOOK_MS)).await;
            let fresh = read.call(());
            if *now.peek() != fresh {
                now.set(fresh);
            }
        }
    });
    let reading = now();
    rsx! {
        for panel in shown {
            {glyph(panel, &reading, open, on_settings)}
        }
    }
}

/// One icon of `panel`, drawn for `reading`.
fn glyph(panel: Panel, reading: &Reading, open: Signal<Option<Panel>>, on_settings: EventHandler<()>) -> Element {
    match panel {
        Panel::Audio => {
            let tone = audio_tone(reading);
            rsx! {
                Icon { panel, tone, title: audio_tip(reading), open, on_settings,
                    path { d: "M1.5 8h2l1.5-4 2.5 8 2-6 1.5 4 1-2h2.5", fill: "none", stroke: tone, stroke_width: "1.4", stroke_linecap: "round", stroke_linejoin: "round" }
                }
            }
        }
        Panel::Midi => {
            let tone = midi_tone(reading);
            rsx! {
                Icon { panel, tone, title: midi_tip(reading), open, on_settings,
                    circle { cx: "8", cy: "8", r: "6.2", fill: "none", stroke: tone, stroke_width: "1.4" }
                    for (x, y) in [(4.6, 8.0), (5.6, 5.4), (8.0, 4.4), (10.4, 5.4), (11.4, 8.0)] {
                        circle { key: "{x}", cx: "{x}", cy: "{y}", r: "0.9", fill: tone }
                    }
                }
            }
        }
        Panel::Sync => {
            let tone = sync_tone(reading);
            rsx! {
                Icon { panel, tone, title: "Sync: {reading.others.len()} others here", open, on_settings,
                    path { d: "M3 6.5a5 5 0 0 1 9-2M13 9.5a5 5 0 0 1-9 2", fill: "none", stroke: tone, stroke_width: "1.4", stroke_linecap: "round" }
                    path { d: "M12.5 1.8v2.9H9.6M3.5 14.2v-2.9h2.9", fill: "none", stroke: tone, stroke_width: "1.4", stroke_linecap: "round", stroke_linejoin: "round" }
                }
            }
        }
    }
}

/// One icon: its glyph in `tone`, lifted while its panel is open.
#[component]
fn Icon(
    panel: Panel,
    tone: &'static str,
    title: String,
    open: Signal<Option<Panel>>,
    on_settings: EventHandler<()>,
    children: Element,
) -> Element {
    let mut open = open;
    let bg = if open() == Some(panel) { RAISED } else { "transparent" };
    let word = format!("{panel:?}").to_lowercase();
    rsx! {
        div {
            "data-status-icon": "{word}",
            "data-status-tone": "{tone}",
            title: "{title}",
            style: "flex:none; width:{ICON_W}px; height:100%; display:flex; align-items:center; justify-content:center; background:{bg}; cursor:pointer;",
            onpointerdown: move |event| event.stop_propagation(),
            // A press opens its dropdown; Audio pressed again opens Settings.
            onclick: move |_| match (open(), panel) {
                (Some(Panel::Audio), Panel::Audio) => {
                    open.set(None);
                    on_settings.call(());
                }
                (Some(now), _) if now == panel => open.set(None),
                _ => open.set(Some(panel)),
            },
            svg { key: "{tone}", width: "17", height: "17", view_box: "0 0 16 16", {children} }
        }
    }
}

/// What a status menu's row does when picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusPick {
    /// Settings, on its section.
    Settings(crate::settings::Section),
}

/// A status icon's menu for `reading`: what it reads (the kit menu's info
/// rows) and the way into its settings, with what each row does.
#[must_use]
pub fn status_rows(panel: Panel, reading: &Reading) -> (Vec<components::MenuRow>, Vec<Option<StatusPick>>) {
    use components::MenuRow;
    let info = |label: &str, value: String| {
        (
            MenuRow::Info {
                label: label.to_owned(),
                value,
            },
            None,
        )
    };
    let quiet = |label: &str| {
        (
            MenuRow::Item {
                label: label.to_owned(),
                checked: false,
                enabled: false,
            },
            None,
        )
    };
    let rows: Vec<(MenuRow, Option<StatusPick>)> = match panel {
        Panel::Audio => vec![
            (MenuRow::Heading("Audio engine".into()), None),
            info(
                "Device",
                if reading.device.is_empty() || reading.device == "null" {
                    "None".to_owned()
                } else {
                    reading.device.clone()
                },
            ),
            info("Rate", reading.rate.map_or("–".to_owned(), |hz| format!("{} kHz", trim_khz(hz)))),
            info("Buffer", reading.block.map_or("–".to_owned(), |frames| format!("{frames} samples"))),
            info(
                "Latency",
                reading.latency_ms.map_or("–".to_owned(), |ms| format!("{ms:.1} ms round trip")),
            ),
            info("Dropouts", reading.dropouts.to_string()),
            info("Sampler", format!("{} late reads", reading.sampler_late_reads)),
            (MenuRow::Separator, None),
            (
                MenuRow::item("Audio Settings…", false),
                Some(StatusPick::Settings(crate::settings::Section::Audio)),
            ),
        ],
        Panel::Midi => {
            let mut rows = vec![(MenuRow::Heading("MIDI inputs".into()), None)];
            match &reading.midi {
                None => rows.push(quiet("MIDI isn't open")),
                Some((inputs, heard)) => {
                    if inputs.is_empty() {
                        rows.push(quiet("No MIDI inputs plugged in"));
                    }
                    rows.extend(inputs.iter().map(|name| info("Input", name.clone())));
                    rows.push(info("Heard", format!("{heard} messages")));
                }
            }
            rows.push((MenuRow::Separator, None));
            rows.push((
                MenuRow::item("MIDI Settings…", false),
                Some(StatusPick::Settings(crate::settings::Section::Midi)),
            ));
            rows
        }
        Panel::Sync => {
            let mut rows = vec![(MenuRow::Heading("In this session".into()), None)];
            if reading.others.is_empty() {
                rows.push(quiet("Only you"));
            }
            rows.extend(reading.others.iter().map(|(name, seat)| info(seat, name.clone())));
            rows
        }
    };
    rows.into_iter().unzip()
}

/// A status icon's menu, the kit's, dropped at `left`, `top` (px, in the
/// layer it's drawn in): under the icons.
#[component]
pub fn StatusMenu(
    read: Callback<(), Reading>,
    open: Signal<Option<Panel>>,
    left: f64,
    top: f64,
    on_settings: EventHandler<crate::settings::Section>,
) -> Element {
    let mut open = open;
    let Some(panel) = open() else { return rsx! {} };
    let (rows, picks) = status_rows(panel, &read.call(()));
    rsx! {
        div { "data-status-panel": "{panel:?}", style: "display:contents;",
            components::Menu {
                rows,
                left,
                top,
                width: STATUS_MENU_W,
                on_pick: move |n: usize| {
                    if let Some(Some(StatusPick::Settings(section))) = picks.get(n) {
                        on_settings.call(*section);
                    }
                },
                on_close: move |()| open.set(None),
            }
        }
    }
}

/// A status menu's width, px.
pub const STATUS_MENU_W: f64 = 300.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_is_red_with_no_device_amber_after_a_dropout_and_green_when_clean() {
        let clean = Reading {
            device: "Apollo x8".into(),
            ..Reading::default()
        };
        assert_eq!(audio_tone(&Reading::default()), DOWN);
        assert_eq!(
            audio_tone(&Reading {
                device: "null".into(),
                ..Reading::default()
            }),
            DOWN
        );
        assert_eq!(audio_tone(&clean), OK);
        assert_eq!(audio_tip(&clean), "Audio: Apollo x8");
        let old = Reading {
            dropouts: 2,
            sampler_late_reads: 1,
            ..clean.clone()
        };
        assert_eq!(audio_tone(&old), OK, "counted a while ago");
        assert_eq!(audio_tone(&Reading { dropping: true, ..old }), WARN);
        for silent in [
            Reading {
                lost: true,
                ..clean.clone()
            },
            Reading {
                device: "offline".into(),
                ..Reading::default()
            },
        ] {
            assert_eq!(audio_tone(&silent), DOWN);
            assert_eq!(audio_tip(&silent), "Audio: no device");
        }
    }

    #[test]
    fn midi_is_green_once_heard_grey_while_quiet_or_with_no_inputs_and_red_when_not_open() {
        let keys = vec!["Keystation".to_owned()];
        let none = Reading {
            midi: Some((Vec::new(), 0)),
            ..Reading::default()
        };
        assert_eq!((midi_tone(&Reading::default()), midi_tone(&none)), (DOWN, QUIET));
        assert_eq!(midi_tip(&Reading::default()), "MIDI: not open");
        assert_eq!(midi_tip(&none), "MIDI: no inputs");
        assert_eq!(
            midi_tone(&Reading {
                midi: Some((keys.clone(), 0)),
                ..Reading::default()
            }),
            QUIET
        );
        assert_eq!(
            midi_tone(&Reading {
                midi: Some((keys, 3)),
                ..Reading::default()
            }),
            OK
        );
    }

    #[test]
    fn a_status_menu_reads_its_engine_and_ends_with_its_settings() {
        let reading = Reading {
            device: "Apollo x8".into(),
            rate: Some(48_000),
            dropouts: 2,
            midi: Some((vec!["Keystation".into()], 12)),
            ..Reading::default()
        };
        let (rows, picks) = status_rows(Panel::Audio, &reading);
        assert!(rows.contains(&components::MenuRow::Info {
            label: "Device".into(),
            value: "Apollo x8".into()
        }));
        assert!(rows.contains(&components::MenuRow::Info {
            label: "Dropouts".into(),
            value: "2".into()
        }));
        assert_eq!(
            picks.last(),
            Some(&Some(StatusPick::Settings(crate::settings::Section::Audio))),
            "the last row: Audio Settings"
        );
        assert_eq!(rows.len(), picks.len());
        let (midi, midi_picks) = status_rows(Panel::Midi, &reading);
        assert!(midi.contains(&components::MenuRow::Info {
            label: "Input".into(),
            value: "Keystation".into()
        }));
        assert_eq!(midi_picks.last(), Some(&Some(StatusPick::Settings(crate::settings::Section::Midi))));
        let (sync, _) = status_rows(Panel::Sync, &Reading::default());
        assert!(sync.contains(&components::MenuRow::Item {
            label: "Only you".into(),
            checked: false,
            enabled: false
        }));
    }

    #[test]
    fn sync_is_green_with_someone_else_here() {
        assert_eq!(sync_tone(&Reading::default()), QUIET);
        assert_eq!(
            sync_tone(&Reading {
                others: vec![("Ana".into(), "phone".into())],
                ..Reading::default()
            }),
            OK
        );
    }
}
