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
    let menu = components::use_menu_button("grid");
    let (mode, ripple_look) = match ripple {
        timeline::Ripple::Off => ("Ripple off", None),
        timeline::Ripple::Track => ("Ripple track", Some(("#edb958", "#181717"))),
        timeline::Ripple::All => ("Ripple all", Some(("#bd372e", "#ffffff"))),
    };
    let magnet_ink = if snap { "#ffffff" } else { DIM };
    let pick = use_callback(move |n: usize| {
        if let Some(Some(grid)) = grids(grid).1.get(n) {
            on_action.call(TimelineAction::SetGrid { grid: *grid });
        }
    });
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
                onmounted: move |event| menu.mounted(&event),
                onclick: move |_| menu.ask(grids(grid).0, 140.0, pick),
                "{label}"
                span { style: "color:{DIM}; font-size:9px;", "▾" }
            }
            // Relative, or landing on a line.
            div {
                "data-snap-relative": "{relative}",
                title: "Relative snap: items keep their distance from the grid",
                style: "{bar_switch(relative)} width:38px; padding:0;",
                onpointerdown: move |event| event.stop_propagation(),
                onclick: move |_| on_action.call(TimelineAction::SetSnapRelative { on: !relative }),
                "Rel"
            }
            {menu.here()}
        }
    }
}

/// The grids to choose from as the kit's menu rows, `grid` ticked, and what
/// each picks (by the row's place).
fn grids(grid: Grid) -> (Vec<components::MenuRow>, Vec<Option<Grid>>) {
    use components::MenuRow;
    let triplet = matches!(grid, Grid::Note { triplet: true, .. });
    let mut rows = vec![MenuRow::item("Smart", grid == Grid::Smart), MenuRow::item("Bar", grid == Grid::Bar)];
    let mut picks = vec![Some(Grid::Smart), Some(Grid::Bar)];
    for value in NOTE_VALUES.into_iter().filter(|value| *value >= 2) {
        let on = matches!(grid, Grid::Note { value: now, .. } if now == value);
        rows.push(MenuRow::item(format!("1/{value}"), on));
        picks.push(Some(Grid::Note { value, triplet }));
    }
    rows.push(MenuRow::Separator);
    picks.push(None);
    let value = match grid {
        Grid::Note { value, .. } => value,
        Grid::Smart | Grid::Bar => 8,
    };
    rows.push(MenuRow::item("Triplets", triplet));
    picks.push(Some(Grid::Note { value, triplet: !triplet }));
    (rows, picks)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The controls with the magnet off, so what's lit is Rel alone.
    #[component]
    fn Controls(relative: bool) -> Element {
        rsx! {
            SnapControls {
                ripple: timeline::Ripple::Off,
                snap: false,
                grid: Grid::Smart,
                label: "Smart".to_owned(),
                relative,
                on_action: |_: TimelineAction| {},
            }
        }
    }

    #[test]
    fn the_relative_button_says_rel_either_way_and_lights_when_on() {
        for relative in [false, true] {
            let mut dom = VirtualDom::new_with_props(Controls, ControlsProps { relative });
            dom.rebuild_in_place();
            let html = dioxus_ssr::render(&dom);
            assert!(html.contains(">Rel<"), "{relative}: {html}");
            assert_eq!(html.contains(LIT), relative, "{html}");
        }
    }

    #[test]
    fn a_row_of_the_grids_menu_picks_the_grid_it_says() {
        let eighths = Grid::Note { value: 8, triplet: false };
        let (rows, picks) = grids(eighths);
        assert_eq!(rows.len(), picks.len());
        let of = |label: &str| {
            let at = rows
                .iter()
                .position(|row| matches!(row, components::MenuRow::Item { label: says, .. } if says == label))
                .expect("a row");
            (matches!(rows[at], components::MenuRow::Item { checked: true, .. }), picks[at])
        };
        assert_eq!(of("Smart"), (false, Some(Grid::Smart)));
        assert_eq!(of("1/8"), (true, Some(eighths)));
        assert_eq!(of("Triplets"), (false, Some(Grid::Note { value: 8, triplet: true })));
        assert_eq!(grids(Grid::Smart).1.last(), Some(&Some(Grid::Note { value: 8, triplet: true })));
    }
}
