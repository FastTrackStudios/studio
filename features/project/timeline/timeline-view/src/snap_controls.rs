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

/// Choose a playback scroll mode. Selecting the active mode catches up
/// immediately after a manual pan.
#[component]
pub(crate) fn FollowButton(follow: bool, continuous: bool, paused: bool, choose: EventHandler<TimelineAction>) -> Element {
    let menu = components::use_menu_button("playhead-follow");
    let pick = use_callback(move |i: usize| {
        choose.call(match i {
            0 => TimelineAction::SetFollow { on: false },
            1 | 2 => TimelineAction::SetFollowMode { continuous: i == 2 },
            _ => return,
        });
    });
    let name = match (follow, paused, continuous) {
        (false, ..) => "Follow",
        (true, true, _) => "Paused",
        (true, false, true) => "Smooth",
        _ => "Page",
    };
    rsx! {
        div {style:"position:relative; flex:none; display:flex;",
            button {
                "data-follow-mode":"{name}", title:"Follow the playhead",
                style:"{bar_switch(follow && !paused)} min-width:72px;",
                onpointerdown:move |e|e.stop_propagation(),
                onmounted:move |e| menu.mounted(&e),
                onclick:move |_|menu.ask(vec![
                    components::MenuRow::item("Follow off",!follow),
                    components::MenuRow::item("Page follow",follow && !continuous),
                    components::MenuRow::item("Continuous follow",follow && continuous),
                ],174.,pick),
                "{name}"
                span {style:"font-size:9px;","▾"}
            }
            {menu.here()}
        }
    }
}

/// The snapping controls: `snap` on, snapping to `grid`, shown as `label`
/// (Smart with what it stands at now), `relative` or absolute. Each change
/// is `on_action`'s.
#[component]
pub fn SnapControls(
    ripple: timeline::Ripple,
    #[props(default)] independent: bool,
    snap: bool,
    grid: Grid,
    #[props(default)] rulers: timeline::Rulers,
    label: String,
    relative: bool,
    targets: timeline::SnapTargets,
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
        if let Some(Some(action)) = choices(grid, targets, rulers).1.get(n) {
            on_action.call(action.clone());
        }
    });
    rsx! {
        div { "data-snap-controls": "", style: "position:relative; flex:none; display:flex; align-items:center; gap:4px;",
            button {
                "data-group-follow": "{!independent}",
                title: if independent {"Edit selected clips alone. Press to follow groups"} else {"Edit linked clips together. Press to suspend group follow in this window"},
                aria_pressed: "{!independent}",
                style: "{bar_switch(!independent)}",
                onpointerdown:move |event|event.prevent_default(),
                onclick:move |_|on_action.call(TimelineAction::SetGroupFollow {on:independent}),
                "Groups"
            }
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
                title: "Choose a grid and snap targets",
                style: "{bar_button(None)} min-width:92px; font-variant-numeric:tabular-nums;",
                onpointerdown: move |event| event.stop_propagation(),
                onmounted: move |event| menu.mounted(&event),
                onclick: move |_| menu.ask(choices(grid,targets,rulers).0, 182.0, pick),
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
        let on = matches!(grid, Grid::Note { value: now, .. } | Grid::Swing {value:now} | Grid::Dotted {value:now} if now == value);
        rows.push(MenuRow::item(format!("1/{value}"), on));
        picks.push(Some(match grid {
            Grid::Swing { .. } => Grid::Swing { value },
            Grid::Dotted { .. } => Grid::Dotted { value },
            _ => Grid::Note { value, triplet },
        }));
    }
    rows.push(MenuRow::Separator);
    picks.push(None);
    let value = match grid {
        Grid::Note { value, .. } | Grid::Dotted { value } | Grid::Swing { value } => value,
        _ => 8,
    };
    rows.push(MenuRow::item("Triplets", triplet));
    picks.push(Some(Grid::Note { value, triplet: !triplet }));
    for (name, choice) in [("Dotted", Grid::Dotted { value }), ("Swing 60%", Grid::Swing { value })] {
        rows.push(MenuRow::item(name, grid == choice));
        picks.push(Some(if grid == choice {
            Grid::Note { value, triplet: false }
        } else {
            choice
        }));
    }
    (rows, picks)
}

fn choices(grid: Grid, t: timeline::SnapTargets, rulers: timeline::Rulers) -> (Vec<components::MenuRow>, Vec<Option<TimelineAction>>) {
    use components::MenuRow;
    use timeline::SnapTargets;
    let (mut rows, grids) = grids(grid);
    let mut picks: Vec<_> = grids
        .into_iter()
        .map(|grid| grid.map(|grid| TimelineAction::SetGrid { grid }))
        .collect();
    let mut rates = Vec::new();
    picks.push(None);
    for (name, choice) in [
        ("1 frame · 24 fps", Grid::Frames { fps: 24 }),
        ("1 frame · 25 fps", Grid::Frames { fps: 25 }),
        ("1 frame · 30 fps", Grid::Frames { fps: 30 }),
        ("1 sample · 44.1 kHz", Grid::Samples { hz: 44100 }),
        ("1 sample · 48 kHz", Grid::Samples { hz: 48000 }),
        ("1 sample · 96 kHz", Grid::Samples { hz: 96000 }),
    ] {
        rates.push(MenuRow::item(name, grid == choice));
        picks.push(Some(TimelineAction::SetGrid { grid: choice }));
    }
    rows.push(MenuRow::submenu("Frames and samples", rates));
    let mut targets = Vec::new();
    picks.push(None);
    for (name, checked, targets_after) in [
        ("Item edges", t.edges, SnapTargets { edges: !t.edges, ..t }),
        ("Edit cursor", t.cursor, SnapTargets { cursor: !t.cursor, ..t }),
        ("Markers and regions", t.marks, SnapTargets { marks: !t.marks, ..t }),
        ("Razor edges", t.razor, SnapTargets { razor: !t.razor, ..t }),
        ("Transient hits", t.hits, SnapTargets { hits: !t.hits, ..t }),
        ("Stretch markers", t.stretch, SnapTargets { stretch: !t.stretch, ..t }),
    ] {
        targets.push(MenuRow::item(name, checked));
        picks.push(Some(TimelineAction::SetSnapTargets { targets: targets_after }));
    }
    rows.push(MenuRow::submenu("Snap to", targets));
    use timeline::{FrameRate::*, RulerMode};
    for primary in [false, true] {
        let mut modes = Vec::new();
        picks.push(None);
        for mode in RulerMode::ALL {
            modes.push(MenuRow::item(
                mode.name(),
                if primary {
                    rulers.main == mode
                } else {
                    rulers.rows().any(|row| row == mode)
                },
            ));
            picks.push(Some(TimelineAction::SetRulers {
                rulers: if primary { rulers.primary(mode) } else { rulers.toggle(mode) },
            }));
        }
        rows.push(MenuRow::submenu(if primary { "Primary ruler" } else { "Show rulers" }, modes));
    }
    let mut rates = Vec::new();
    picks.push(None);
    for (name, rate) in [
        ("23.976 fps", Film23976),
        ("24 fps", Film24),
        ("25 fps", Pal25),
        ("29.97 drop-frame", Drop2997),
        ("30 fps", Video30),
    ] {
        rates.push(MenuRow::item(name, rulers.rate == rate));
        let mut next = rulers;
        next.rate = rate;
        picks.push(Some(TimelineAction::SetRulers { rulers: next }));
    }
    rows.push(MenuRow::submenu("Timecode rate", rates));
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
                targets: Default::default(),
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
            let button = html.split("<div").find(|part| part.contains("data-snap-relative")).unwrap();
            assert_eq!(button.split("</div>").next().unwrap().contains(LIT), relative, "{html}");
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
        assert!(grids(Grid::Smart).1.contains(&Some(Grid::Note { value: 8, triplet: true })));
    }
}

#[test]
fn the_grid_menu_offers_exact_and_musical_steps() {
    let (rows, picks) = choices(Grid::Smart, Default::default(), Default::default());
    let rows = components::flatten(&rows);
    assert_eq!(rows.len(), picks.len());
    for wanted in [
        "Dotted",
        "Swing 60%",
        "1 frame · 25 fps",
        "1 sample · 48 kHz",
        "Timecode",
        "29.97 drop-frame",
    ] {
        assert!(
            rows.iter()
                .any(|(row, _)| matches!(row, components::MenuRow::Item{label,..} if label == wanted)),
            "missing {wanted}"
        );
    }
}
