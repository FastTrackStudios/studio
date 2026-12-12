//! The top bar — old Studio's tablet `topbar.rs` `TopBar`, on this rig.
//! Kept: the sidebar toggle with the mode tabs over it, the MIDI and Audio
//! lights, the meters, the rules between. The Audio light is the engine's
//! health (red while an xrun is under 5 s old, as the old one went amber).
//! Beside it, what a bass player needs to see at a glance: the interface,
//! its block and the round trip.
//! `narrow` (a tablet held upright) keeps the interface, its rate, the
//! lights and the meters, and drops the rest to what is wrong (xruns).
//! The old "Start audio" badge is here as "Load rig", while the app has no rig
//! playing ([`RigHere`]).
//! Cut: the practice player, Panic, Mute, the CPU chip (this engine reports
//! no DSP load to the screen).

use dioxus::prelude::*;

use super::shell::{Meters, Rule, TopBar as SignalTopBar};
use super::sidebar::{RigHere, RigState};
use super::tokens::*;
use crate::adapter::Rig;

#[component]
pub fn TopBar(sidebar: bool, on_sidebar: EventHandler<()>, status: Element, #[props(default)] narrow: bool, #[props(default)] engine: Option<super::status::EngineStatus>, mode: u32, on_mode: EventHandler<u32>) -> Element {
    let rig = use_context::<Rig>();
    let health = rig.health.read().clone();
    let device = cut(&rig.live.device, if narrow { 12 } else { 28 });
    let (block, rate) = (rig.live.block, rig.live.rate);
    // An unplugged profile has no block size to say.
    let rate_words = if block > 0 { format!("{block} @ {} kHz", rate / 1000) } else { format!("{} kHz", rate / 1000) };
    let xruns = health.xruns.unwrap_or(0);
    let round_trip = format!("{:.1} ms", health.round_trip_ms);
    let label = format!("font-size: 13px; font-weight: 650; color: {INK_3}; white-space: nowrap; padding: 0 8px; font-variant-numeric: tabular-nums;");
    rsx! {
        SignalTopBar {
            sidebar,
            on_sidebar: move |()| on_sidebar.call(()),
            side: rsx! { ModeTabs { mode, on_mode } },
            span { style: "flex: 1;", onmousedown: move |_| super::shell::drag_window() }
            // The app's own switches (Signal: auto patches), at the right.
            {status}
            LoadBadge { narrow }
            // Upright, an interface that isn't running has no room to say so.
            if !narrow || block > 0 {
                span { style: "align-self: center; font-size: 14px; font-weight: 700; color: {INK}; white-space: nowrap; padding: 0 8px;", "{device}" }
            }
            span { style: "align-self: center; {label}", "{rate_words}" }
            // Upright, the round trip and a clean xrun count wait for a wider bar.
            if !narrow {
                span { style: "align-self: center; {label}", "{round_trip}" }
            }
            if !narrow || xruns > 0 {
                span { style: "align-self: center; {label} color: {pick(health.ok(), INK_3, VOID)};", "{xruns} xruns" }
            }
            if !rig.live.autosaves {
                {
                    let saving = rig.clone();
                    rsx! {
                        button {
                            "data-save-to-library": "",
                            style: "align-self: center; margin: 0 {pick(narrow, 4, 8)}px; padding: 6px {pick(narrow, 8, 12)}px; border: 1px solid {RULE_STRONG}; border-radius: {R}; background: transparent; color: {INK_2}; font-size: 13px; font-weight: 650; white-space: nowrap; cursor: pointer;",
                            onclick: move |_| saving.save_to_library(),
                            {if narrow { "Save" } else { "Save to library" }}
                        }
                    }
                }
            }
            Rule {}
            // Old Signal's status icons (its iPad top bar's Panic glyph, MIDI
            // and Audio lights), each a press that says what's wrong; and,
            // the app's, Engine Status (what it follows).
            if super::program_now().is_some() {
                super::status::ProgramToggle {}
            }
            if let Some(engine) = engine.clone() {
                super::status::EngineStatusIcon { status: engine }
            }
            super::status::EngineWarning { failed: engine.and_then(|engine| engine.failed) }
            super::status::MidiLight {}
            super::status::AudioLight {}
            Rule {}
            Meters {
                input: 0.0,
                output: health.level(),
                phones_level: 0.0,
                house: false,
                phones: false,
            }
        }
    }
}

/// `s` cut to `max` characters with "…" (no `text-overflow` in Blitz).
fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut c: String = s.chars().take(max.saturating_sub(1)).collect();
        c.push('…');
        c
    }
}

/// The sidebar's three tabs, the rig frame's. This build plays the profile
/// only: Profile is lit, and the Setlist tab (when the app lends one) lists
/// the set beside it; Preset does nothing.
#[component]
fn ModeTabs(mode: u32, on_mode: EventHandler<u32>) -> Element {
    rsx! {
        super::shell::ModeTabs {
            mode,
            aria: "Sidebar: the %",
            on_pick: move |picked: u32| on_mode.call(picked),
        }
    }
}

/// The old tablet's "Start audio" badge, for this app's Load: an outlined
/// pill in the amber while no rig plays (red after a Load that failed). The
/// app lends it ([`RigHere`]); a panel of Session has none.
#[component]
fn LoadBadge(narrow: bool) -> Element {
    let Some(here) = try_use_context::<RigHere>() else {
        return rsx! {};
    };
    let RigState::Controller { failed } = &here.state else {
        return rsx! {};
    };
    let failed = failed.is_some();
    let label = match (failed, narrow) {
        (true, _) => "Retry load",
        (false, true) => "Load",
        (false, false) => "Load rig",
    };
    let (ink, bg, edge) = if failed { (DANGER_INK, VOID, VOID) } else { (MODIFIED, CLEAR, MODIFIED) };
    let on_load = here.on_load;
    rsx! {
        div { style: "align-self: stretch; display: flex; align-items: center; padding: 0 10px; flex-shrink: 0;",
            button {
                "data-signal-load-badge": "",
                style: "height: {HIT}px; padding: 0 12px; display: flex; align-items: center; gap: 8px; border-radius: 999px; border: 1.5px solid {edge}; background: {bg}; color: {ink}; font-family: {FONT}; font-size: 13px; font-weight: 750; white-space: nowrap; cursor: pointer; box-sizing: border-box;",
                onclick: move |_| on_load.call(true),
                svg { key: "{ink}", width: "14", height: "14", view_box: "0 0 16 16",
                    path { d: "M1.5 8h2l1.5-4 2.5 8 2-6 1.5 4 1-2h2.5", fill: "none", stroke: ink, stroke_width: "1.6", stroke_linecap: "round", stroke_linejoin: "round" }
                }
                "{label}"
            }
        }
    }
}
