//! Snapping, in the arrangement's top toolbar left of the zoom: the magnet
//! (on or off, N), the grid it snaps to (a chip; pressed, its menu), and
//! whether an item keeps its distance from the grid (relative) or lands on
//! a line (absolute). Each sends the view's own action, as `session do`
//! would.

use timeline::{Grid, NOTE_VALUES, TimelineAction};

use crate::prelude::*;

const INK: &str = "#c8ccd4";
const DIM: &str = "#8b9099";
const LIT: &str = "#3b82f6";
const FACE: &str = "#2a2d33";
const RIM: &str = "#3a3e46";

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
    let (mode, background, foreground) = match ripple {
        timeline::Ripple::Off => ("Ripple off", FACE, INK),
        timeline::Ripple::Track => ("Ripple track", "#edb958", "#181717"),
        timeline::Ripple::All => ("Ripple ALL", "#bd372e", "#ffffff"),
    };
    let magnet_ink = if snap { "#ffffff" } else { DIM };
    let magnet_bg = if snap { LIT } else { "transparent" };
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
                style: "flex:none; width:94px; height:22px; border:0; border-radius:4px; background:{background}; color:{foreground}; font:600 12px sans-serif; cursor:pointer;",
                onpointerdown: move |event| event.prevent_default(),
                onclick: move |_| on_action.call(TimelineAction::CycleRipple),
                "{mode}"
            }
            // The magnet.
            div {
                "data-snap": "{snap}",
                title: if snap { "Snapping on (N)" } else { "Snapping off (N)" },
                style: "flex:none; width:24px; height:20px; display:flex; align-items:center; justify-content:center; border-radius:5px; background:{magnet_bg}; cursor:pointer;",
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
                style: "flex:none; min-width:64px; height:20px; padding:0 8px; display:flex; align-items:center; justify-content:center; gap:4px; border-radius:5px; \
                        background:{FACE}; border:1px solid {RIM}; color:{INK}; font-size:11px; font-variant-numeric:tabular-nums; cursor:pointer; white-space:nowrap;",
                onpointerdown: move |event| event.stop_propagation(),
                onclick: move |_| open.toggle(),
                "{label}"
                span { style: "color:{DIM}; font-size:9px;", "▾" }
            }
            // Absolute or relative.
            div {
                "data-snap-relative": "{relative}",
                title: if relative { "Relative: items move in grid steps, keeping their distance from it" } else { "Absolute: an item's start lands on a line" },
                style: "flex:none; height:20px; padding:0 6px; display:flex; align-items:center; border-radius:5px; background:{FACE}; border:1px solid {RIM}; \
                        color:{INK}; font-size:11px; cursor:pointer;",
                onpointerdown: move |event| event.stop_propagation(),
                onclick: move |_| on_action.call(TimelineAction::SetSnapRelative { on: !relative }),
                if relative { "Rel" } else { "Abs" }
            }
            if open() {
                div {
                    "data-grid-menu": "",
                    style: "position:absolute; top:24px; left:28px; z-index:40; min-width:120px; padding:4px; border-radius:7px; background:#1f2126; \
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
