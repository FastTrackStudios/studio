//! The tuner — old Signal's `perform.rs` `TunerOverlay`, its Tailwind
//! classes written out as inline styles (Blitz has no Tailwind here), the
//! sizes and colours kept. It covers the main area above the dock, so the
//! switches stay in reach (the old one covered the window: its switches
//! were under the feet). In tune within ±3 cents (the old: ±5).

use dioxus::prelude::*;

use super::tokens::*;
use crate::adapter::Rig;

/// Cents either side that read as in tune.
pub const IN_TUNE_CENTS: f32 = 3.0;

#[component]
pub fn TunerOverlay() -> Element {
    let rig = use_context::<Rig>();
    let view = rig.tuner.read().clone();
    let r = view.reading;
    let cents = if r.active { view.cents } else { 0.0 };
    // Needle position: −50..+50 cents → 0..100%.
    let needle_pct = 50.0 + cents.clamp(-50.0, 50.0);
    let in_tune = r.active && cents.abs() <= IN_TUNE_CENTS;
    let needle_color = if in_tune { super::tokens::LIVE } else { "#eab308" };
    let note_color = if in_tune {
        super::tokens::LIVE
    } else if r.active {
        "#e4e4e7"
    } else {
        "#3f3f46"
    };
    let mono = "font-family: 'SF Mono', Menlo, monospace;";
    let close = rig.clone();
    rsx! {
        div {
            style: "position: absolute; left: 0; top: 0; right: 0; bottom: 0; z-index: 50; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 24px; background: rgba(0,0,0,0.9); font-family: {FONT};",
            onclick: move |_| close.show_tuner(false),
            span { style: "font-size: 10px; font-weight: 600; text-transform: uppercase; letter-spacing: 3px; color: {INK_3};", "Tuner" }
            // The note, huge — the only thing that matters from stage distance.
            span { style: "font-size: 96px; font-weight: 700; line-height: 1; color: {note_color};",
                if r.active { "{r.note}" } else { "—" }
            }
            div { style: "display: flex; align-items: baseline; gap: 16px; {mono}",
                span { style: "font-size: 20px; color: {INK_3};",
                    if r.active { {format!("{:.1} Hz", r.freq_hz)} } else { "—" }
                }
                span { style: "font-size: 20px; color: {needle_color};",
                    if r.active { {format!("{cents:+.1} ¢")} } else { "" }
                }
            }
            // Cents scale: centre line = in tune, the needle the offset.
            div { style: "position: relative; width: 420px; max-width: 80%; height: 40px;",
                div { style: "position: absolute; left: 0; right: 0; top: 50%; height: 1px; background: #3f3f46;" }
                div { style: "position: absolute; left: 50%; top: 4px; bottom: 4px; width: 1px; background: #71717a;" }
                if r.active {
                    div { style: "position: absolute; top: 0; bottom: 0; left: {needle_pct}%; width: 4px; border-radius: 4px; background: {needle_color};" }
                }
            }
            span { style: "font-size: 14px; color: {INK_3}; {mono}",
                if r.active {
                    {format!("{:+.0} cents · {:.1} Hz", r.cents, r.freq_hz)}
                } else {
                    "listening…"
                }
            }
            span { style: "font-size: 12px; color: rgba(142,142,152,0.6);", "tap anywhere to close" }
        }
    }
}
