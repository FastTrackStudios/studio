//! Where the rig's sound is made, under the profile in the sidebar: an
//! app that can play the rig two ways lends an [`AudioHere`] (a context:
//! the [`AudioPanel`] now, as a signal, so the sidebar redraws as it changes).
//!
//! - **Practice**: the rig in this browser. The input (a device and its
//!   channel), the output, the latency the browser reports, and a measured
//!   round trip (a click through a loopback), with a plain verdict on
//!   whether it's playable live.
//! - **Live**: the rig runs natively on a machine (Signal as a Remote
//!   device), and this screen controls it over a link (its address and its
//!   pass).
//!
//! Each choice comes back as a press ([`AudioPanel`]'s handlers); the
//! panel holds nothing of its own.

use dioxus::prelude::*;

use super::tokens::*;

/// Where the sound is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RigMode {
    /// In this browser.
    Practice,
    /// On a machine running Signal natively, controlled from here.
    Live,
}

/// A device the browser offers: its id, and what a person reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDevice {
    pub id: String,
    pub label: String,
}

/// The rig in this browser: its devices and its latency.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Practice {
    pub inputs: Vec<AudioDevice>,
    /// The input playing (its id), if one is open.
    pub input: Option<String>,
    /// The input's channels, as the browser gave them, and the one played (0-based).
    pub channels: u32,
    pub channel: u32,
    pub outputs: Vec<AudioDevice>,
    pub output: Option<String>,
    /// The browser can pick the output (Chrome, Edge); else it plays on the system's.
    pub can_choose_output: bool,
    /// What the browser says its output adds (base and output latency), ms.
    pub reported_ms: Option<f64>,
    /// The round trip measured through a loopback, ms.
    pub measured_ms: Option<f64>,
    pub measuring: bool,
    /// Why the channel picked isn't playing, or the measure heard nothing.
    pub note: Option<String>,
    /// The browser's own word on latency (Safari's, say).
    pub browser: Option<String>,
}

/// The link to a machine's rig.
#[derive(Debug, Clone, PartialEq)]
pub enum LinkState {
    Off,
    Connecting,
    /// Joined; the control link's round trip, ms (not the audio's: that is the machine's own).
    Up {
        control_ms: Option<f64>,
    },
    Failed(String),
}

/// The rig on another machine: where, and how the link stands.
#[derive(Debug, Clone, PartialEq)]
pub struct Live {
    /// Its address (`wss://…`), as last used.
    pub address: String,
    /// Whether a pass is remembered (it is never shown).
    pub has_pass: bool,
    pub state: LinkState,
}

/// What the app lends the sidebar (a context): the mode, each mode's
/// state, and the presses.
#[derive(Clone, PartialEq)]
pub struct AudioPanel {
    /// The rig loaded names amps, pedals or cabinets that come with the
    /// desktop app alone.
    pub desktop_only: bool,
    pub mode: RigMode,
    pub practice: Practice,
    pub live: Live,
    pub on_mode: EventHandler<RigMode>,
    /// An input and its channel (0-based) picked.
    pub on_input: EventHandler<(String, u32)>,
    pub on_output: EventHandler<String>,
    pub on_measure: EventHandler<()>,
    /// Connect to `address` with `pass` (empty: the one remembered).
    pub on_connect: EventHandler<(String, String)>,
    pub on_disconnect: EventHandler<()>,
}

/// The context the sidebar reads the panel from: none while the app has none to show.
#[derive(Clone, Copy, PartialEq)]
pub struct AudioHere(pub ReadSignal<Option<AudioPanel>>);

/// How playable a round trip is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Not measured: the browser's figure leaves out the input's half.
    Unmeasured,
    /// At most 12 ms: as a hardware rig feels.
    Live,
    /// At most 20 ms: playable, a little late.
    Tight,
    /// More: practice only.
    Practice,
}

/// The verdict on a measured round trip (`None`: not measured).
#[must_use]
pub fn verdict(measured_ms: Option<f64>) -> Verdict {
    match measured_ms {
        None => Verdict::Unmeasured,
        Some(ms) if ms <= 12.0 => Verdict::Live,
        Some(ms) if ms <= 20.0 => Verdict::Tight,
        Some(_) => Verdict::Practice,
    }
}

impl Verdict {
    /// In words, as the panel says it.
    #[must_use]
    pub fn words(self) -> &'static str {
        match self {
            Verdict::Unmeasured => "Not measured",
            Verdict::Live => "Live",
            Verdict::Tight => "Tight",
            Verdict::Practice => "Practice only",
        }
    }

    fn colour(self) -> &'static str {
        match self {
            Verdict::Unmeasured => INK_2,
            Verdict::Live => LIVE,
            Verdict::Tight => WARN,
            Verdict::Practice => MODIFIED,
        }
    }
}

/// The channels to pick from, as a person counts them.
#[must_use]
pub fn channel_choices(channels: u32) -> Vec<(u32, String)> {
    (0..channels.max(1))
        .map(|channel| (channel, format!("Input {}", channel + 1)))
        .collect()
}

/// A latency in ms, as the panel prints it.
#[must_use]
pub fn ms(value: f64) -> String {
    if value < 10.0 {
        format!("{value:.1} ms")
    } else {
        format!("{value:.0} ms")
    }
}

fn select_style() -> String {
    format!(
        "flex: 1; min-width: 0; height: 34px; padding: 0 8px; border-radius: {R}; border: 1px solid {RULE_STRONG}; background: {SHEET_2}; color: {INK}; font-family: {FONT}; font-size: 13px;"
    )
}

fn small_button() -> String {
    format!(
        "flex-shrink: 0; height: 34px; padding: 0 12px; border-radius: {R}; border: 1px solid {RULE_STRONG}; background: {FILL}; color: {INK}; font-family: {FONT}; font-size: 13px; font-weight: 650; cursor: pointer;"
    )
}

fn mode_button(on: bool) -> String {
    let (bg, ink) = if on { (LIVE_BG, LIVE) } else { (CLEAR, INK_2) };
    format!(
        "flex: 1; height: 32px; border-radius: {R}; border: 1px solid {RULE_STRONG}; background: {bg}; color: {ink}; font-family: {FONT}; font-size: 13px; font-weight: 700; cursor: pointer;"
    )
}

/// The panel, under the rig's row.
#[component]
pub fn AudioRow(panel: AudioPanel) -> Element {
    let on_mode = panel.on_mode;
    let practice = panel.mode == RigMode::Practice;
    rsx! {
        div { "data-signal-audio": if practice { "practice" } else { "live" }, style: "flex-shrink: 0; display: flex; flex-direction: column; gap: 8px; padding: 10px 12px 12px 16px; border-bottom: 1px solid {RULE};",
            div { style: "display: flex; gap: 6px;",
                button { "data-signal-audio-mode": "practice", style: mode_button(practice), onclick: move |_| on_mode.call(RigMode::Practice), "Practice · this browser" }
                button { "data-signal-audio-mode": "live", style: mode_button(!practice), onclick: move |_| on_mode.call(RigMode::Live), "Live · Signal app" }
            }
            if practice {
                PracticeRow { panel: panel.clone() }
            } else {
                LiveRow { panel: panel.clone() }
            }
        }
    }
}

#[component]
fn PracticeRow(panel: AudioPanel) -> Element {
    let practice = panel.practice.clone();
    let (on_input, on_output, on_measure) = (panel.on_input, panel.on_output, panel.on_measure);
    let input = practice.input.clone().unwrap_or_default();
    let output = practice.output.clone().unwrap_or_default();
    let verdict = verdict(practice.measured_ms);
    let colour = verdict.colour();
    let headline = match (practice.measured_ms, practice.reported_ms) {
        (Some(measured), _) => format!("{} round trip without the patch", ms(measured)),
        (None, Some(reported)) => format!("{} + input (unmeasured)", ms(reported)),
        (None, None) => "Latency: load the rig".to_owned(),
    };
    let picked_input = input.clone();
    rsx! {
        div { style: "display: flex; align-items: baseline; gap: 8px;",
            span { "data-signal-latency": practice.measured_ms.map(|value| format!("{value:.2}")).unwrap_or_default(), style: "font-size: 20px; font-weight: 800; color: {colour};", "{headline}" }
        }
        span { "data-signal-verdict": "{verdict:?}", style: "font-size: 12px; line-height: 1.35; color: {colour};", "{verdict.words()}" }
        // First of what's said: a rig heard without its amp otherwise sounds broken.
        if panel.desktop_only {
            span { "data-signal-desktop-only": "", style: "font-size: 12px; line-height: 1.35; color: {MODIFIED};", "The amps, pedals and cabinets that come with the desktop app aren't available on the web: your sound passes through them." }
        }
        if let Some(said) = practice.browser.clone() {
            span { style: "font-size: 12px; line-height: 1.35; color: {INK_3};", "{said}" }
        }
        div { style: "display: flex; gap: 6px; align-items: center;",
            span { style: "width: 48px; font-size: 12px; color: {INK_3};", "Input" }
            select {
                "data-signal-input": "",
                style: select_style(),
                disabled: practice.inputs.is_empty(),
                onchange: move |event| on_input.call((event.value(), 0)),
                if practice.inputs.is_empty() {
                    option { value: "", "Load the rig to pick an input" }
                }
                for device in practice.inputs.iter() {
                    option { key: "{device.id}", value: "{device.id}", selected: device.id == input, "{device.label}" }
                }
            }
        }
        div { style: "display: flex; gap: 6px; align-items: center;",
            span { style: "width: 48px; font-size: 12px; color: {INK_3};", "Channel" }
            select {
                "data-signal-channel": "",
                style: select_style(),
                disabled: practice.inputs.is_empty(),
                onchange: move |event| on_input.call((picked_input.clone(), event.value().parse().unwrap_or(0))),
                for (channel, label) in channel_choices(practice.channels) {
                    option { key: "{channel}", value: "{channel}", selected: channel == practice.channel, "{label}" }
                }
            }
        }
        div { style: "display: flex; gap: 6px; align-items: center;",
            span { style: "width: 48px; font-size: 12px; color: {INK_3};", "Output" }
            if practice.can_choose_output {
                select {
                    "data-signal-output": "",
                    style: select_style(),
                    onchange: move |event| on_output.call(event.value()),
                    option { value: "", selected: output.is_empty(), "System default" }
                    for device in practice.outputs.iter() {
                        option { key: "{device.id}", value: "{device.id}", selected: device.id == output, "{device.label}" }
                    }
                }
            } else {
                span { style: "flex: 1; font-size: 12px; color: {INK_2};", "This browser plays on the system's output: choose the interface there." }
            }
        }
        div { style: "display: flex; gap: 8px; align-items: center;",
            button {
                "data-signal-measure": "",
                style: small_button(),
                disabled: practice.measuring || practice.inputs.is_empty(),
                onclick: move |_| on_measure.call(()),
                if practice.measuring { "Measuring…" } else { "Measure round trip" }
            }
            if let Some(reported) = practice.reported_ms {
                span { style: "font-size: 12px; color: {INK_3};", "browser says {ms(reported)} out" }
            }
        }
        if let Some(note) = practice.note.clone() {
            span { "data-signal-audio-note": "", style: "font-size: 12px; line-height: 1.35; color: {MODIFIED};", "{note}" }
        }
    }
}

#[component]
fn LiveRow(panel: AudioPanel) -> Element {
    let live = panel.live.clone();
    let (on_connect, on_disconnect) = (panel.on_connect, panel.on_disconnect);
    let mut address = use_signal(|| live.address.clone());
    let mut pass = use_signal(String::new);
    let (said, colour) = match &live.state {
        LinkState::Off => ("Not connected".to_owned(), INK_2),
        LinkState::Connecting => ("Connecting…".to_owned(), WARN),
        LinkState::Up { control_ms: Some(control) } => (format!("Connected · controls {}", ms(*control)), LIVE),
        LinkState::Up { control_ms: None } => ("Connected".to_owned(), LIVE),
        LinkState::Failed(why) => (format!("Couldn't connect: {why}"), VOID),
    };
    let up = matches!(live.state, LinkState::Up { .. } | LinkState::Connecting);
    let placeholder = if live.has_pass { "Pass (remembered)" } else { "Pass" };
    rsx! {
        crate::KeysBack {}
        input {
            "data-signal-live-address": "",
            style: select_style(),
            placeholder: "wss://the-computer:47713",
            value: "{address}",
            disabled: up,
            oninput: move |event| address.set(event.value()),
        }
        if !up {
            input {
                "data-signal-live-pass": "",
                style: select_style(),
                r#type: "password",
                placeholder: placeholder,
                value: "{pass}",
                oninput: move |event| pass.set(event.value()),
            }
        }
        div { style: "display: flex; gap: 8px; align-items: center;",
            span { "data-signal-link": "{said}", style: "flex: 1; min-width: 0; font-size: 13px; color: {colour};", "{said}" }
            if up {
                button { "data-signal-live-disconnect": "", style: small_button(), onclick: move |_| on_disconnect.call(()), "Disconnect" }
            } else {
                button { "data-signal-live-connect": "", style: small_button(), onclick: move |_| on_connect.call((address(), pass())), "Connect" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_verdict_follows_the_measured_round_trip_only() {
        assert_eq!(verdict(None), Verdict::Unmeasured);
        assert_eq!(verdict(Some(7.9)), Verdict::Live);
        assert_eq!(verdict(Some(12.0)), Verdict::Live);
        assert_eq!(verdict(Some(14.2)), Verdict::Tight);
        assert_eq!(verdict(Some(20.0)), Verdict::Tight);
        assert_eq!(verdict(Some(64.0)), Verdict::Practice);
        assert!(Verdict::Practice.words().contains("Practice only"));
    }

    #[test]
    fn channels_are_counted_from_one_and_there_is_always_one() {
        assert_eq!(channel_choices(2), [(0, "Input 1".to_owned()), (1, "Input 2".to_owned())]);
        assert_eq!(channel_choices(0), [(0, "Input 1".to_owned())]);
        assert_eq!(channel_choices(32)[24], (24, "Input 25".to_owned()));
    }

    #[test]
    fn latencies_print_to_a_tenth_under_ten() {
        assert_eq!(ms(2.6667), "2.7 ms");
        assert_eq!(ms(64.4), "64 ms");
    }
}
