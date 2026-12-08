//! The top bar — old Studio's tablet `topbar.rs` `TopBar`, on this rig.
//! Kept: the sidebar toggle with the mode tabs over it, the MIDI and Audio
//! lights, the meters, the rules between. The Audio light is the engine's
//! health (red while an xrun is under 5 s old, as the old one went amber).
//! Beside it, what a bass player needs to see at a glance: the interface,
//! its block and the round trip.
//! Cut: the practice player, Panic, Mute, the CPU chip (this engine reports
//! no DSP load to the screen), the audio-start badge.

use dioxus::prelude::*;

use super::shell::{Indicator, Meters, Rule, TopBar as SignalTopBar};
use super::tokens::*;
use crate::adapter::Rig;

#[component]
pub fn TopBar(sidebar: bool, on_sidebar: EventHandler<()>) -> Element {
    let rig = use_context::<Rig>();
    let health = rig.health.read().clone();
    let audio = if health.ok() { LIVE } else { VOID };
    let device = cut(&rig.live.device, 28);
    let (block, rate) = (rig.live.block, rig.live.rate);
    let xruns = health.xruns.unwrap_or(0);
    let round_trip = format!("{:.1} ms", health.round_trip_ms);
    let label = format!(
        "font-size: 13px; font-weight: 650; color: {INK_3}; white-space: nowrap; padding: 0 8px; font-variant-numeric: tabular-nums;"
    );
    rsx! {
        SignalTopBar {
            sidebar,
            on_sidebar: move |()| on_sidebar.call(()),
            side: rsx! { ModeTabs {} },
            span { style: "flex: 1;" }
            span { style: "align-self: center; font-size: 14px; font-weight: 700; color: {INK}; white-space: nowrap; padding: 0 8px;", "{device}" }
            span { style: "align-self: center; {label}", "{block} @ {rate / 1000} kHz" }
            span { style: "align-self: center; {label}", "{round_trip}" }
            span { style: "align-self: center; {label} color: {pick(health.ok(), INK_3, VOID)};", "{xruns} xruns" }
            if !rig.live.autosaves {
                {
                    let saving = rig.clone();
                    rsx! {
                        button {
                            "data-save-to-library": "",
                            style: "align-self: center; margin: 0 8px; padding: 6px 12px; border: 1px solid {RULE_STRONG}; border-radius: {R}; background: transparent; color: {INK_2}; font-size: 13px; font-weight: 650; cursor: pointer;",
                            onclick: move |_| saving.save_to_library(),
                            "Save to library"
                        }
                    }
                }
            }
            Rule {}
            Indicator { kind: "midi", tone: pick(health.midi, LIVE, INK_3), onclick: move |_| {} }
            Indicator { kind: "audio", tone: audio, onclick: move |_| {} }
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

/// The footswitch mode as the rig frame's three tabs. This build plays the
/// profile only: Profile is lit, the others do nothing.
#[component]
fn ModeTabs() -> Element {
    rsx! {
        super::shell::ModeTabs {
            mode: 1,
            aria: "Footswitches play the %",
            on_pick: move |_: u32| {},
        }
    }
}
