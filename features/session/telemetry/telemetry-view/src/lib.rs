//! Telemetry's choice on screen, the same in every app (docs/telemetry.md):
//!
//! - [`TelemetryNotice`]: the first-run notice, a card over the window's
//!   foot. It says what is sent, where to and how to turn it off, and stands
//!   in nobody's way: the app works under it. An answer is kept, so it is
//!   asked once.
//! - [`TelemetrySettings`]: the switch, a page of Settings. It shows what is
//!   in force ([`shown`]): the person's choice, or the variable of the
//!   environment that decides instead.
//! - [`SettingsButton`] and [`SettingsSheet`]: Settings for the apps that
//!   have no Settings window (Signal, Keyflow), the switch in it.
//!
//! An app's window calls [`use_telemetry`] and draws the notice (and the
//! sheet) over itself. A window that doesn't (a test, a picture, the web,
//! where nothing is sent) has no notice and no button.

use std::time::Duration;

use app_frame::look::{DIM, FAINT, INK, PILL, RED, RIM};
use dioxus::prelude::*;
use telemetry::privacy::{self, InForce};

const FONT: &str = "-apple-system, 'SF Pro Text', system-ui, 'Segoe UI', Roboto, 'Helvetica Neue', sans-serif";
/// A switch that's on, as Settings' are.
const LIT: &str = "#3b82f6";
/// A card's ground, over the window.
const CARD: &str = "#1b1c20";

/// How often what is in force is read again while it's on screen: another
/// window, or another app, may have answered.
const LOOK: Duration = Duration::from_secs(1);

/// What is sent, in the notice and beside the switch.
const SENT: &str = "How long things take, errors and crash reports, with the app's version, the kind of computer and a random id for this install. Your songs, names, files and audio are never sent.";

/// When a change counts: the choice is read once, as an app starts.
const NEXT_START: &str = "A change takes effect the next time the app opens.";

/// Where it is sent, as a person reads an address.
fn place() -> &'static str {
    privacy::DEFAULT_ENDPOINT.trim_start_matches("https://")
}

/// The choice, read and kept, and whether the Settings sheet is open.
#[derive(Clone, Copy, PartialEq)]
pub struct Telemetry {
    pub read: Callback<(), InForce>,
    /// Keeps on or off; refused: why.
    pub keep: Callback<bool, Result<(), String>>,
    /// Whether [`SettingsSheet`] is open.
    pub settings: Signal<bool>,
}

/// This install's choice, given to everything under this window (its
/// [`SettingsButton`]s).
pub fn use_telemetry() -> Telemetry {
    let read = use_callback(|()| InForce::here());
    let keep = use_callback(|on: bool| privacy::keep_here(on));
    let settings = use_signal(|| false);
    use_context_provider(|| Telemetry { read, keep, settings })
}

/// `on` kept. Refused: what to say (the log says only that it was: why names
/// a folder of the person's, and the log may be sent).
fn kept(telemetry: Telemetry, on: bool) -> Result<(), String> {
    telemetry.keep.call(on).map_err(|why| {
        tracing::warn!(on, "telemetry: the choice wasn't kept");
        format!("Your choice wasn't saved: {why}")
    })
}

/// What is in force, read now and again while the caller is on screen.
fn use_in_force(telemetry: Telemetry) -> Signal<InForce> {
    let mut now = use_signal(|| telemetry.read.call(()));
    use_future(move || async move {
        loop {
            futures_timer::Delay::new(LOOK).await;
            let fresh = telemetry.read.call(());
            if *now.peek() != fresh {
                now.set(fresh);
            }
        }
    });
    now
}

/// The switch as it's drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub on: bool,
    /// The variable that decides instead of the switch: it can't be pressed.
    pub decided_by: Option<&'static str>,
    pub note: String,
}

/// The switch for what is in force.
#[must_use]
pub fn shown(in_force: InForce) -> Shown {
    match in_force {
        InForce::Choice(consent) => Shown {
            on: consent.allows_export(),
            decided_by: None,
            note: NEXT_START.to_owned(),
        },
        InForce::Environment(name) => Shown {
            on: false,
            decided_by: Some(name),
            note: format!("Turned off on this computer by {name}. The switch can't change it while that is set."),
        },
    }
}

// The notice

/// The first-run notice, over the foot of the window, `foot` px up from it
/// (clear of an app's own foot). Nothing once it's answered, here or in
/// another window, or when the environment has turned telemetry off.
#[component]
pub fn TelemetryNotice(telemetry: Telemetry, #[props(default = 16.0)] foot: f64) -> Element {
    let mut asking = use_signal(|| telemetry.read.call(()).needs_notice());
    rsx! {
        if asking() {
            Notice { telemetry, foot, ondone: move |()| asking.set(false) }
        }
    }
}

#[component]
fn Notice(telemetry: Telemetry, foot: f64, ondone: EventHandler<()>) -> Element {
    let in_force = use_in_force(telemetry);
    let mut failed = use_signal(|| None::<String>);
    use_effect(move || {
        if !in_force.read().needs_notice() {
            ondone.call(());
        }
    });
    let answer = use_callback(move |on: bool| match kept(telemetry, on) {
        Ok(()) => ondone.call(()),
        Err(why) => failed.set(Some(why)),
    });
    let place = place();
    rsx! {
        div {
            "data-telemetry-notice": "",
            role: "region",
            aria_label: "What this app sends",
            style: "position:absolute; right:16px; bottom:{foot}px; z-index:60; width:400px; max-width:calc(100% - 32px); box-sizing:border-box; padding:14px 16px; \
                    display:flex; flex-direction:column; gap:8px; border-radius:12px; border:1px solid {RIM}; background:{CARD}; color:{INK}; font-family:{FONT}; font-size:13px; line-height:18px;",
            div { style: "font-size:14px; font-weight:700;", "This app sends usage and crash reports" }
            div { style: "color:{DIM};", "{SENT}" }
            div { style: "color:{DIM};", "It goes to FastTrackStudio ({place}) and helps us fix what breaks. You can change this later in Settings. {NEXT_START}" }
            if let Some(why) = failed() {
                div { "data-telemetry-failed": "", role: "alert", style: "color:{RED};", "{why}" }
            }
            div { style: "display:flex; justify-content:flex-end; gap:8px; margin-top:4px;",
                if failed.read().is_some() {
                    // Nothing can be kept: put away for this run, asked again at the next.
                    Press { mark: "close", label: "Close", onpress: move |()| ondone.call(()) }
                }
                Press { mark: "off", label: "Turn it off", onpress: move |()| answer.call(false) }
                Press { mark: "on", label: "OK", main: true, onpress: move |()| answer.call(true) }
            }
        }
    }
}

/// A button of the notice or the sheet.
#[component]
fn Press(mark: &'static str, label: &'static str, #[props(default)] main: bool, onpress: EventHandler<()>) -> Element {
    let (ground, ink) = if main { (LIT, "#ffffff") } else { ("transparent", INK) };
    rsx! {
        button {
            "data-telemetry-press": "{mark}",
            r#type: "button",
            style: "flex:none; height:34px; padding:0 14px; border-radius:8px; border:1px solid {RIM}; background:{ground}; color:{ink}; font-family:{FONT}; font-size:13px; font-weight:600; cursor:pointer;",
            onclick: move |_| onpress.call(()),
            "{label}"
        }
    }
}

// Settings

/// The switch and what it's about: a card of Settings, titled as its
/// others are.
#[component]
pub fn TelemetrySettings(telemetry: Telemetry) -> Element {
    let mut in_force = use_in_force(telemetry);
    let mut failed = use_signal(|| None::<String>);
    let Shown { on, decided_by, note } = shown(in_force());
    let locked = decided_by.is_some();
    let place = place();
    let (track, align) = if on { (LIT, "flex-end") } else { ("#26282d", "flex-start") };
    let (opacity, cursor) = if locked { ("0.45", "default") } else { ("1", "pointer") };
    let decides = decided_by.unwrap_or("choice");
    rsx! {
        div { style: "display:flex; flex-direction:column; gap:6px; color:{INK}; font-family:{FONT}; font-size:13px;",
            div { style: "padding:0 4px; font-size:11px; font-weight:600; letter-spacing:0.04em; text-transform:uppercase; color:{FAINT};", "Privacy" }
            div { style: "border:1px solid {RIM}; border-radius:10px; background:{CARD}; padding:10px 14px; display:flex; flex-direction:column; gap:8px;",
                div { style: "min-height:30px; display:flex; align-items:center; gap:14px;",
                    span { style: "flex:1 1 0; min-width:0;", "Send usage and crash reports" }
                    div {
                        "data-settings-toggle": "telemetry",
                        "data-settings-on": "{on}",
                        "data-telemetry-decides": "{decides}",
                        role: "switch",
                        aria_label: "Send usage and crash reports",
                        aria_checked: "{on}",
                        aria_disabled: "{locked}",
                        style: "display:flex;align-items:center;justify-content:{align};box-sizing:border-box;padding:2px;flex:none;width:38px;height:22px; border-radius:11px; background:{track}; border:1px solid {RIM}; opacity:{opacity}; cursor:{cursor};",
                        onclick: move |_| {
                            if locked {
                                return;
                            }
                            failed.set(kept(telemetry, !on).err());
                            // As it is now, whether or not it was kept.
                            in_force.set(telemetry.read.call(()));
                        },
                        div { style: "flex:none;width:16px; height:16px; border-radius:8px; background:#ffffff;" }
                    }
                }
                if let Some(why) = failed() {
                    div { "data-telemetry-failed": "", role: "alert", style: "color:{RED}; font-size:12px; line-height:16px;", "{why}" }
                }
                div { style: "color:{DIM}; font-size:12px; line-height:16px;", "{note}" }
                div { style: "color:{DIM}; font-size:12px; line-height:16px;", "{SENT} It goes to FastTrackStudio ({place})." }
            }
        }
    }
}

/// Opens the [`SettingsSheet`]: a gear, `width` by `height` px. Nothing in a
/// window with no choice to show ([`use_telemetry`]).
#[component]
pub fn SettingsButton(#[props(default = 28.0)] width: f64, #[props(default = 24.0)] height: f64) -> Element {
    let Some(telemetry) = try_use_context::<Telemetry>() else {
        return rsx! {};
    };
    let mut open = telemetry.settings;
    rsx! {
        div {
            "data-settings-open": "",
            role: "button",
            aria_label: "Settings",
            title: "Settings",
            style: "flex:none; width:{width}px; height:{height}px; display:flex; align-items:center; justify-content:center; border-radius:6px; cursor:pointer;",
            // The title strip's drag isn't meant.
            onpointerdown: move |event| event.stop_propagation(),
            onclick: move |_| open.set(true),
            svg { width: "16", height: "16", view_box: "0 0 16 16", style: "width:16px; height:16px;",
                circle { cx: "8", cy: "8", r: "2.2", fill: "none", stroke: DIM, stroke_width: "1.4" }
                circle { cx: "8", cy: "8", r: "4.7", fill: "none", stroke: DIM, stroke_width: "1.4" }
                path { d: "M8 1.2v2.1M8 12.7v2.1M1.2 8h2.1M12.7 8h2.1M3.2 3.2l1.5 1.5M11.3 11.3l1.5 1.5M12.8 3.2l-1.5 1.5M4.7 11.3l-1.5 1.5", fill: "none", stroke: DIM, stroke_width: "1.6", stroke_linecap: "round" }
            }
        }
    }
}

/// Settings, over the window while it's open: a press beside it, or Done,
/// puts it away.
#[component]
pub fn SettingsSheet(telemetry: Telemetry) -> Element {
    let mut open = telemetry.settings;
    if !open() {
        return rsx! {};
    }
    rsx! {
        div {
            "data-settings-sheet": "",
            style: "position:absolute; inset:0; z-index:70; display:flex; align-items:center; justify-content:center; background:rgba(0,0,0,0.55);",
            onclick: move |_| open.set(false),
            div {
                role: "dialog",
                aria_label: "Settings",
                style: "width:480px; max-width:calc(100% - 32px); max-height:80%; overflow-y:auto; box-sizing:border-box; padding:18px; display:flex; flex-direction:column; gap:14px; \
                        border-radius:12px; border:1px solid {RIM}; background:{PILL}; color:{INK}; font-family:{FONT};",
                onclick: move |event| event.stop_propagation(),
                div { style: "font-size:16px; font-weight:700;", "Settings" }
                TelemetrySettings { telemetry }
                div { style: "display:flex; justify-content:flex-end;",
                    Press { mark: "done", label: "Done", main: true, onpress: move |()| open.set(false) }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
