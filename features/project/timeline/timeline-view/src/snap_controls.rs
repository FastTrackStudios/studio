//! Snapping, in the arrangement's top toolbar left of the zoom: the magnet
//! (on or off, N), the grid it snaps to (a chip; pressed, its menu), and
//! whether an item keeps its distance from the grid (relative) or lands on
//! a line (absolute). Each sends the view's own action, as `session do`
//! would.

use timeline::{Grid, NOTE_VALUES, TimelineAction};

use crate::prelude::*;

const INK: &str = "#e8e9ec";
const DIM: &str = "#969eab";
const LIT: &str = "#3b82f6";
const FACE: &str = "#26282d";
const RIM: &str = "#2a2c31";

/// A button of the arrangement's top toolbar: one height, one corner, one
/// text, whatever it says. `lit` is its colour while it's on.
pub(crate) fn bar_button(lit: Option<(&str, &str)>) -> String {
    let (ground, ink, rim) = lit.map_or((FACE, INK, RIM), |(ground, ink)| (ground, ink, ground));
    format!(
        "flex:none; box-sizing:border-box; height:22px; padding:0 8px; display:flex; align-items:center; justify-content:center; gap:5px; \
         border:1px solid {rim}; border-radius:5px; background:{ground}; color:{ink}; font-family:inherit; font-size:12px; font-weight:500; \
         line-height:1; white-space:nowrap; cursor:pointer;"
    )
}

/// A bar button that is on or off: blue while it's on.
pub(crate) fn bar_switch(on: bool) -> String {
    bar_button(on.then_some((LIT, "#ffffff")))
}

/// The snapping controls: `snap` on, snapping to `grid`, shown as `label`
/// (Smart with what it stands at now), `relative` or absolute. Each change
/// is `on_action`'s.
#[component]
pub fn SnapControls(
    ripple: timeline::Ripple,
    snap: bool,
    grid: Grid,
    label: String,
    relative: bool,
    on_action: EventHandler<TimelineAction>,
) -> Element {
    let mut open = use_signal(|| false);
    let (mode, ripple_look) = match ripple {
        timeline::Ripple::Off => ("Ripple off", None),
        timeline::Ripple::Track => ("Ripple track", Some(("#edb958", "#181717"))),
        timeline::Ripple::All => ("Ripple all", Some(("#bd372e", "#ffffff"))),
    };
    let magnet_ink = if snap { "#ffffff" } else { DIM };
    let triplet = matches!(grid, Grid::Note { triplet: true, .. });
    let mut pick = move |grid: Grid| {
        on_action.call(TimelineAction::SetGrid { grid });
        open.set(false);
    };
    rsx! {
        div { "data-snap-controls": "", style: "position:relative; flex:none; display:flex; align-items:center; gap:4px;",
            button {
                "data-ripple": "{mode}",
                title: "Cycle ripple editing (Alt+P)",
                // As wide whichever it says: a press moves nothing beside it.
                style: "{bar_button(ripple_look)} width:92px;",
                onpointerdown: move |event| event.prevent_default(),
                onclick: move |_| on_action.call(TimelineAction::CycleRipple),
                "{mode}"
            }
            // The magnet.
            div {
                "data-snap": "{snap}",
                title: if snap { "Snapping on (N)" } else { "Snapping off (N)" },
                style: "{bar_switch(snap)} width:28px; padding:0;",
                onpointerdown: move |event| event.stop_propagation(),
                onclick: move |_| on_action.call(TimelineAction::SetSnap { on: !snap }),
                svg { width: "14", height: "14", view_box: "0 0 16 16", style: "width:14px; height:14px;",
                    path { d: "M4 2v6a4 4 0 0 0 8 0V2", fill: "none", stroke: "{magnet_ink}", stroke_width: "2.4" }
                    path { d: "M2.8 2h2.4M10.8 2h2.4", stroke: "{magnet_ink}", stroke_width: "2.4" }
                }
            }
            // The grid: what it snaps to now; pressed, the menu.
            div {
                "data-grid": "{label}",
                title: "The grid snapping snaps to",
                style: "{bar_button(None)} min-width:92px; font-variant-numeric:tabular-nums;",
                onpointerdown: move |event| event.stop_propagation(),
                onclick: move |_| open.toggle(),
                "{label}"
                span { style: "color:{DIM}; font-size:9px;", "▾" }
            }
            // Absolute or relative.
            div {
                "data-snap-relative": "{relative}",
                title: if relative { "Relative: items move in grid steps, keeping their distance from it" } else { "Absolute: an item's start lands on a line" },
                style: "{bar_button(None)} width:38px; padding:0;",
                onpointerdown: move |event| event.stop_propagation(),
                onclick: move |_| on_action.call(TimelineAction::SetSnapRelative { on: !relative }),
                if relative { "Rel" } else { "Abs" }
            }
            if open() {
                components::OnTop { on_close: move |()| open.set(false) }
                div {
                    "data-grid-menu": "",
                    style: "position:absolute; top:26px; left:128px; z-index:40; min-width:120px; padding:4px; border-radius:7px; background:#1f2126; \
                            border:1px solid {RIM}; box-shadow:0 6px 18px rgba(0,0,0,0.45); display:flex; flex-direction:column; gap:1px;",
                    onpointerdown: move |event| event.stop_propagation(),
                    GridRow { text: "Smart".to_owned(), on: grid == Grid::Smart, pick: EventHandler::new(move |()| pick(Grid::Smart)) }
                    GridRow { text: "Bar".to_owned(), on: grid == Grid::Bar, pick: EventHandler::new(move |()| pick(Grid::Bar)) }
                    for value in NOTE_VALUES.into_iter().filter(|value| *value >= 2) {
                        GridRow {
                            key: "{value}",
                            text: format!("1/{value}"),
                            on: matches!(grid, Grid::Note { value: now, .. } if now == value),
                            pick: EventHandler::new(move |()| pick(Grid::Note { value, triplet })),
                        }
                    }
                    div { style: "height:1px; margin:3px 2px; background:{RIM};" }
                    GridRow {
                        text: "Triplets".to_owned(),
                        on: triplet,
                        pick: EventHandler::new(move |()| {
                            let value = match grid {
                                Grid::Note { value, .. } => value,
                                Grid::Smart | Grid::Bar => 8,
                            };
                            pick(Grid::Note { value, triplet: !triplet });
                        }),
                    }
                }
            }
        }
    }
}

/// One row of the grid's menu, ticked when it's the one now.
#[component]
fn GridRow(text: String, on: bool, pick: EventHandler<()>) -> Element {
    let ink = if on { "#ffffff" } else { INK };
    let bg = if on { LIT } else { "transparent" };
    rsx! {
        div {
            "data-grid-row": "{text}",
            style: "height:22px; padding:0 8px; display:flex; align-items:center; border-radius:5px; background:{bg}; color:{ink}; font-size:12px; cursor:pointer;",
            onclick: move |_| pick.call(()),
            "{text}"
        }
    }
}
