//! The quantise bar: what the lines are, how much of each move is made,
//! how it's made, and what it comes to before it's asked for.

use audio_editor::{Method, Quantise};
use dioxus::prelude::*;

use crate::controls::{Gap, Number};
use crate::model::quantise::{joined, split};
use components::Press;

/// How tall it is.
pub const TALL: f64 = 36.0;

/// What the settings come to, as the engine worked it out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Comes {
    /// How far off the hits are on average, ms: now, and once made.
    pub before: f64,
    pub after: f64,
    pub moves: usize,
}

/// The bar; `ongroove` is told where across the window its list opens.
#[component]
pub fn QuantiseBar(
    quantise: Quantise,
    /// The track it plays like, named.
    #[props(default)]
    groove: Option<String>,
    /// What it comes to; none until the engine has said.
    #[props(default)]
    comes: Option<Comes>,
    /// The settings moved on since `comes`.
    #[props(default)]
    working: bool,
    /// Only from the first picked hit to the last.
    #[props(default)]
    part: bool,
    /// The engine is at something.
    #[props(default)]
    busy: bool,
    onset: EventHandler<Quantise>,
    ongroove: EventHandler<f64>,
    onapply: EventHandler<()>,
) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    let set = move |change: &dyn Fn(&mut Quantise)| {
        let mut next = quantise;
        change(&mut next);
        onset.call(next);
    };
    let mut held = use_signal(|| None::<std::rc::Rc<MountedData>>);
    let (straight, triplet) = quantise.grid.map_or((0, false), split);
    let label = format!("flex:none; padding:0 4px 0 8px; font-size:11px; color:{};", chrome.text_dim.css());
    let faded = if working || comes.is_none() { "0.45" } else { "1" };
    let ready = comes.is_some_and(|comes| comes.moves > 0) && !busy;
    let does = match comes {
        _ if busy => "Quantising\u{2026}".to_owned(),
        Some(comes) if comes.moves == 1 => "Move 1 hit".to_owned(),
        Some(comes) if comes.moves > 0 => format!("Move {} hits", counted(comes.moves)),
        None if working => "Working it out\u{2026}".to_owned(),
        _ => "Nothing to move".to_owned(),
    };
    rsx! {
        div {
            "data-quantise-bar": "",
            style: "flex:none; height:{TALL}px; padding:0 8px; display:flex; align-items:center; gap:2px; overflow-x:auto; overflow-y:hidden; border-bottom:1px solid {chrome.border.css()};",
            Press { name: "Lines from the playing", word: "Auto", on: quantise.grid.is_none(), onpress: move |()| set(&|q| q.grid = None) }
            for (division, word) in [(4u32, "1/4"), (8, "1/8"), (16, "1/16"), (32, "1/32")] {
                Press {
                    key: "{word}",
                    name: word,
                    word,
                    on: straight == division,
                    onpress: move |()| set(&|q| q.grid = Some(joined(division, triplet))),
                }
            }
            Press {
                name: "Triplets",
                word: "Triplet",
                on: triplet,
                off: quantise.grid.is_none(),
                onpress: move |()| set(&|q| q.grid = Some(joined(straight, !triplet))),
            }
            span { style: "{label}", "Swing" }
            Number {
                name: "Swing", value: quantise.swing, home: 0.0, range: (0.0, 50.0), per_px: 0.25, step: 1.0, unit: "%",
                off: quantise.grid.is_none(),
                onset: move |to| set(&|q| q.swing = to),
            }
            span { style: "{label}", "Strength" }
            Number {
                name: "Strength", value: quantise.strength, home: 100.0, range: (0.0, 100.0), per_px: 0.5, step: 1.0, unit: "%",
                onset: move |to| set(&|q| q.strength = to),
            }
            span { style: "{label}", "Leave within" }
            Number {
                name: "Leave within", value: quantise.leave_ms, home: Quantise::default().leave_ms, range: (0.0, 50.0), per_px: 0.1, step: 0.5, unit: " ms",
                onset: move |to| set(&|q| q.leave_ms = to),
            }
            Gap {}
            div {
                style: "flex:none; display:flex;",
                onmounted: move |event| held.set(Some(event.data())),
                Press {
                    name: "Play like a track",
                    word: groove.map_or_else(|| "Groove".to_owned(), |name| if quantise.follow_reference { format!("Follow {name}") } else { format!("Like {name}") }),
                    on: quantise.groove.is_some(),
                    onpress: move |()| {
                        let Some(button) = held.peek().clone() else { return };
                        spawn(async move {
                            // A host that can't say where it is opens it at the left.
                            ongroove.call(button.get_client_rect().await.map_or(0.0, |rect| rect.origin.x));
                        });
                    },
                }
            }
            Gap {}
            Press { name: "Slice", word: "Slice", on: quantise.method == Method::Slice, onpress: move |()| set(&|q| q.method = Method::Slice) }
            Press { name: "Stretch", word: "Stretch", on: quantise.method == Method::Stretch, onpress: move |()| set(&|q| q.method = Method::Stretch) }
            div { style: "flex:1 1 0; min-width:8px;" }
            if let Some(comes) = comes {
                div {
                    "data-quantise-comes": "{comes.before:.1} {comes.after:.1}",
                    title: "How far off the hits are on average",
                    style: "flex:none; padding:0 10px; display:flex; align-items:baseline; gap:6px; opacity:{faded}; font-size:13px; font-variant-numeric:tabular-nums; white-space:nowrap; color:{chrome.text.css()};",
                    span { "{comes.before:.1}" }
                    span { style: "color:{chrome.text_dim.css()};", "\u{2192}" }
                    span { style: "font-weight:600; color:{chrome.text_bright.css()};", "{comes.after:.1} ms" }
                }
            }
            if part {
                span { style: "flex:none; padding:0 8px 0 0; font-size:11px; color:{chrome.text_dim.css()};", "Picked hits" }
            }
            Press { name: "Quantise", word: does, on: ready, off: !ready, onpress: move |()| onapply.call(()) }
        }
    }
}

/// A count with its thousands apart: 1,371.
#[must_use]
pub fn counted(n: usize) -> String {
    let digits = n.to_string();
    let first = digits.len() % 3;
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && at % 3 == first {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::counted;

    #[test]
    fn thousands_are_apart() {
        assert_eq!(
            [7, 371, 1371, 21371, 1_021_371].map(counted),
            ["7", "371", "1,371", "21,371", "1,021,371"]
        );
    }
}
