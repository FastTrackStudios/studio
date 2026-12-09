//! Ignition's tabs (a setlist's, and Realtime's), laid out as a phone's
//! video page with its comments: the stage's feed across the top (16:9
//! today: [`FEED_ASPECT`]), the panel's whole width, the same on every
//! Ignition tab; and under it, down to the pill, a sheet of that tab's
//! controls. The feed is the app's to draw (the phone's stage in process,
//! the desktop's stage-viz pane), rendered into that rectangle alone. A
//! press on the feed shows the visualizer's settings over it, as a video's
//! controls come up; the sheet's head hides the feed (the sheet takes the
//! whole height) and shows it again.

use dioxus::prelude::*;
use launcher_model::navigation::Tab;

use crate::icons::{I, Icon};

/// The feed's shape: 16:9.
pub const FEED_ASPECT: (u32, u32) = (16, 9);

/// The feed's height for a panel `width` wide (a phone's 402 pt, 226 pt).
#[must_use]
pub fn feed_height(width: f64) -> f64 {
    (width * f64::from(FEED_ASPECT.1) / f64::from(FEED_ASPECT.0)).round()
}

/// The sections of `tab`'s controls: to be designed, none wired yet but
/// Ignition's output, which says where the lights go.
#[must_use]
pub fn sections(tab: Tab) -> &'static [&'static str] {
    match tab {
        Tab::Ignition => &["Output", "Now", "Master", "Blackout and flash", "Tap tempo"],
        Tab::Looks => &["Looks", "Color", "Position", "Beam"],
        Tab::LightFx => &["Chases", "Strobe", "Movement", "Speed"],
        Tab::Rig => &["Groups", "Fixtures"],
        Tab::Cues => &["Cue list"],
        Tab::Overview
        | Tab::Notes
        | Tab::Chart
        | Tab::Lyrics
        | Tab::Session
        | Tab::Mixer
        | Tab::SessionFx
        | Tab::Signal
        | Tab::Switches
        | Tab::Macros
        | Tab::Browser
        | Tab::More
        | Tab::Album
        | Tab::Review => &[],
    }
}

/// Where the lights can go: the stage only (what works today), this phone
/// as the desk, or a desk joined on the network (Studio on a Mac or an
/// iPad). The two last are coming.
pub const OUTPUTS: [(&str, bool); 3] = [("Preview only", true), ("This phone as the desk", false), ("Join a desk", false)];

/// The visualizer's settings, over the feed when it's pressed: the view,
/// the picture's quality, the haze, and the rest. None is wired yet.
pub const SETTINGS: [(&str, I); 4] = [("View", I::Video), ("Quality", I::Layers), ("Haze", I::Moon), ("Settings", I::Settings)];

/// Whether the visualizer's settings show after a press on the feed.
#[must_use]
pub fn settings_after_press(showing: bool) -> bool {
    !showing
}

/// An Ignition tab: `feed` (the stage) at the top; `tab`'s controls under
/// it, with `status` (where the lights come from, what a frame takes).
/// `on_feed` is told when the feed is hidden (false) or shown again: a
/// hidden feed's stage needn't draw.
#[component]
pub fn LightsView(feed: Element, tab: Tab, status: String, #[props(default)] on_feed: Option<EventHandler<bool>>) -> Element {
    let mut settings = use_signal(|| false);
    let mut shown = use_signal(|| true);
    let toggle = move |()| {
        let now = !shown();
        shown.set(now);
        settings.set(false);
        if let Some(on_feed) = on_feed {
            on_feed.call(now);
        }
    };
    rsx! {
        div { class: "ln-lights", "data-home-lights": "{tab.name()}", "data-lights-feed-shown": "{shown}",
            if shown() {
                div { class: "ln-lights-feed", "data-lights-feed": "", onclick: move |_| settings.set(settings_after_press(settings())),
                    {feed}
                    if settings() {
                        VisualizerSettings {}
                    }
                }
            }
            LightControls { tab, status, feed_shown: shown(), on_toggle_feed: toggle }
        }
    }
}

/// The visualizer's settings, a row of round buttons across the feed's top.
#[component]
pub fn VisualizerSettings() -> Element {
    rsx! {
        div { class: "ln-viz-settings", "data-lights-settings": "",
            for (name, icon) in SETTINGS {
                button { key: "{name}", class: "ln-viz-set", title: "{name}", "data-lights-setting": "{name}",
                    // Not wired: a press here isn't the feed's.
                    onclick: move |event| event.stop_propagation(),
                    Icon { name: icon, size: 20 }
                }
            }
        }
    }
}

/// `tab`'s controls, a sheet under the feed: its handle, its head (the
/// visualizer hidden or shown), the feed's status line and the tab's
/// sections (empty: to be designed; Ignition's output says where the
/// lights go).
#[component]
pub fn LightControls(tab: Tab, status: String, feed_shown: bool, on_toggle_feed: EventHandler<()>) -> Element {
    let toggle_title = if feed_shown { "Hide the visualizer" } else { "Show the visualizer" };
    rsx! {
        section { class: "ln-controls", "data-lights-controls": "{tab.name()}",
            div { class: "ln-ctl-handle" }
            div { class: "ln-ctl-head",
                h2 { class: "ln-ctl-title", "{tab.name()}" }
                div { class: "ln-ctl-tools",
                    button { class: "ln-ctl-tool", title: toggle_title, "data-lights-press": "feed",
                        onclick: move |_| on_toggle_feed.call(()),
                        Icon { name: if feed_shown { I::ChevDown } else { I::Video }, size: 22 }
                    }
                }
            }
            div { class: "ln-ctl-body",
                if !status.is_empty() {
                    p { class: "ln-ctl-status", "data-lights-status": "{status}", "{status}" }
                }
                for name in sections(tab).iter() {
                    div { key: "{name}", class: "ln-sec", "data-lights-section": "{name}",
                        h3 { class: "ln-h", "{name}" }
                        if *name == "Output" {
                            for (output, works) in OUTPUTS {
                                div { key: "{output}", class: if works { "ln-ctl-row on" } else { "ln-ctl-row" }, "data-lights-output": "{output}",
                                    span { "{output}" }
                                    if !works {
                                        span { class: "ln-ctl-soon", "Coming" }
                                    }
                                }
                            }
                        } else {
                            div { class: "ln-ctl-row", "—" }
                        }
                    }
                }
            }
        }
    }
}

/// A Session or Signal tab, its page to be designed: its name and what it
/// will hold.
#[component]
pub fn PartView(tab: Tab) -> Element {
    let what = match tab {
        Tab::Session => "The song's arrangement, its tracks and sections.",
        Tab::Mixer => "The session's mix.",
        Tab::SessionFx => "The session's effects.",
        Tab::Signal => "The rig the song plays through.",
        Tab::Switches => "The rig's switches, by song and section.",
        Tab::Macros => "The rig's macros.",
        _ => "",
    };
    rsx! {
        div { class: "ln-part", "data-home-part": "{tab.name()}",
            h2 { class: "ln-ctl-title", "{tab.name()}" }
            p { class: "ln-none", "{what}" }
        }
    }
}
