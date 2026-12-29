//! The top toolbar's zoom, at its right (Logic's): horizontal, how many
//! pixels a second, on a log scale over the zoom's range; vertical, how
//! tall the rows are, on a log scale from a single line to one track
//! taking most of the lanes, the next one's top still showing (Logic's,
//! the owner, 2026-12-15). Its readout is the share of the lanes a track
//! takes.
//!
//! The slider is drawn from `div`s (Blitz has no range input): a press on
//! its track sets it there, one on its knob holds it, a drag moves it. Which
//! drag and double click does what is the value controls' mouse map's
//! (`zoom.time`, `zoom.rows` in `value_drag`): a plain drag follows the
//! pointer, Shift moves it ten times finer from where it was, a double click
//! puts it back.

use dioxus::prelude::*;
use timeline_view_model::gesture::{DEFAULT_ZOOM, ZOOM_RANGE};

/// How wide a slider's track is, px (Logic's: small, beside its glyph).
const TRACK_W: f64 = 56.0;
/// Its knob's size, px.
const KNOB: f64 = 10.0;
/// How far the knob goes, px: from one end of the track to the other.
const TRAVEL: f64 = TRACK_W - KNOB;

/// The most of the lanes one track takes at the rows' tallest: the next
/// track's top still shows under it (Logic's).
pub const MOST_SHARE: f64 = 0.8;
/// The least a row is drawn, px: a single line (Logic's).
pub const LEAST_ROW_PX: f64 = 16.0;

/// Where `zoom` (pixels a second) sits on the slider, 0 to 1, log scaled.
#[must_use]
pub fn zoom_to_slider(zoom: f64) -> f64 {
    let (low, high) = (ZOOM_RANGE.0.ln(), ZOOM_RANGE.1.ln());
    ((zoom.clamp(ZOOM_RANGE.0, ZOOM_RANGE.1).ln() - low) / (high - low)).clamp(0.0, 1.0)
}

/// The zoom at `at` (0 to 1) along the slider.
#[must_use]
pub fn slider_to_zoom(at: f64) -> f64 {
    let (low, high) = (ZOOM_RANGE.0.ln(), ZOOM_RANGE.1.ln());
    (low + at.clamp(0.0, 1.0) * (high - low)).exp()
}

/// Where a slider is with the pointer at `x` along its track, a drag
/// `does` that began at `pressed` (the pointer's x, and where the slider
/// was): a plain drag brings the knob's middle under the pointer, or holds
/// the knob where it was pressed, so that press alone moves nothing; a fine
/// one moves from where it was, [`value_drag::FINE`] times slower.
#[must_use]
pub fn slider_dragged(does: value_drag::Does, pressed: (f64, f64), x: f64) -> f64 {
    let on_knob = (pressed.0 - knob_middle(pressed.1)).abs() <= KNOB / 2.0;
    if on_knob || does == value_drag::Does::AdjustFine {
        value_drag::moved(pressed.1, x - pressed.0, 1.0 / TRAVEL, does, (0.0, 1.0))
    } else {
        ((x - KNOB / 2.0) / TRAVEL).clamp(0.0, 1.0)
    }
}

/// The knob's middle along the track, px, with the slider at `at`.
fn knob_middle(at: f64) -> f64 {
    at.clamp(0.0, 1.0) * TRAVEL + KNOB / 2.0
}

/// The rows' zoom a view keeps inside, least and most, when its lanes are
/// `lanes_h` px tall and a row `row_h` px at 1: from a line [`LEAST_ROW_PX`]
/// tall to one track taking [`MOST_SHARE`] of the lanes.
#[must_use]
pub fn rows_range(lanes_h: f64, row_h: f64) -> (f64, f64) {
    let row_h = row_h.max(1.0);
    let least = (LEAST_ROW_PX / row_h).clamp(timeline::MIN_ROWS, timeline::MAX_ROWS);
    let most = (MOST_SHARE * lanes_h / row_h).clamp(least, timeline::MAX_ROWS);
    (least, most)
}

/// Where `rows` sits on the vertical slider, 0 to 1, log scaled over `range`.
#[must_use]
pub fn rows_to_slider(rows: f64, (least, most): (f64, f64)) -> f64 {
    let (low, high) = (least.max(f64::EPSILON).ln(), most.max(f64::EPSILON).ln());
    if high - low < 1e-9 {
        return 1.0;
    }
    ((rows.clamp(least, most).ln() - low) / (high - low)).clamp(0.0, 1.0)
}

/// The rows at `at` (0 to 1) along the vertical slider.
#[must_use]
pub fn slider_to_rows(at: f64, (least, most): (f64, f64)) -> f64 {
    let (low, high) = (least.max(f64::EPSILON).ln(), most.max(f64::EPSILON).ln());
    (low + at.clamp(0.0, 1.0) * (high - low)).exp()
}

/// [`ZoomSliders`] at the view's zoom and rows' zoom as drawn now (`live`,
/// moved by each step of a zoom as it goes), read here alone: the sliders
/// follow a zoom tool's drag or the wheel in real time.
#[component]
pub fn LiveZoomSliders(
    live: ReadSignal<(f64, f64)>,
    range: (f64, f64),
    fill_rows: f64,
    on_zoom: EventHandler<f64>,
    on_rows: EventHandler<f64>,
) -> Element {
    let (zoom, rows) = live();
    rsx! {
        ZoomSliders { zoom, rows, range, fill_rows, on_zoom, on_rows }
    }
}

/// Horizontal then vertical zoom. `range`: the rows' least and most in this
/// view ([`rows_range`]); `fill_rows`: the rows at which one track would
/// fill the lanes (the readout's 1.0).
#[component]
pub fn ZoomSliders(
    zoom: f64,
    rows: f64,
    range: (f64, f64),
    fill_rows: f64,
    on_zoom: EventHandler<f64>,
    on_rows: EventHandler<f64>,
) -> Element {
    let _ = fill_rows;
    rsx! {
        div { "data-zoom-sliders": "", style: "flex:none; display:flex; align-items:center; gap:10px;",
            Slider {
                mark: "vertical",
                place: value_drag::Place::ZoomRows,
                home: rows_to_slider(1.0, range),
                title: "Vertical zoom: from a line a track to one taking most of the lanes (its share of them)",
                glyph: "M8 2v12M5 4.5 8 2l3 2.5M5 11.5 8 14l3-2.5",
                at: rows_to_slider(rows, range),
                readout: String::new(),
                onset: move |at: f64| on_rows.call(slider_to_rows(at, range)),
            }
            Slider {
                mark: "horizontal",
                place: value_drag::Place::ZoomTime,
                home: zoom_to_slider(DEFAULT_ZOOM),
                title: "Horizontal zoom",
                glyph: "M2 8h12M4.5 5 2 8l2.5 3M11.5 5 14 8l-2.5 3",
                at: zoom_to_slider(zoom),
                readout: String::new(),
                onset: move |at: f64| on_zoom.call(slider_to_zoom(at)),
            }
        }
    }
}

/// One slider: its glyph, its track and knob, and a readout. `home`:
/// where a reset puts it.
#[component]
fn Slider(
    mark: &'static str,
    place: value_drag::Place,
    title: &'static str,
    glyph: &'static str,
    at: f64,
    home: f64,
    readout: String,
    onset: EventHandler<f64>,
) -> Element {
    let values = try_use_context::<value_drag::ValueMap>().unwrap_or_default();
    // A drag under way: what it does, and where it was pressed (x, at).
    let mut dragging = use_signal(|| None::<(value_drag::Does, (f64, f64))>);
    let held = |modifiers: Modifiers| value_drag::Held {
        ctrl: modifiers.ctrl() || modifiers.meta(),
        shift: modifiers.shift(),
        alt: modifiers.alt(),
    };
    let (pressing, double) = (values.clone(), values);
    let fill = knob_middle(at).round();
    let knob = fill - KNOB / 2.0;
    rsx! {
        div { "data-zoom-slider": "{mark}", "data-mouse-place": "{place.name()}", title: "{title}", style: "display:flex; align-items:center; gap:4px;",
            svg { width: "11", height: "11", view_box: "0 0 16 16", style: "width:11px; height:11px; flex:none;",
                path { d: glyph, fill: "none", stroke: "#9ca0a8", stroke_width: "1.8", stroke_linecap: "round", stroke_linejoin: "round" }
            }
            div {
                // Held: its moves come wherever the pointer goes.
                "data-pointer-capture": "",
                style: "position:relative; width:{TRACK_W}px; height:14px; cursor:pointer;",
                // A press holds the pointer (prevented, the window keeps
                // sending it): a drag off the track carries on.
                onmousedown: move |event| {
                    event.prevent_default();
                    event.stop_propagation();
                    let Some(does) = pressing.drag(place, held(event.modifiers())) else { return };
                    let x = event.element_coordinates().x;
                    dragging.set(Some((does, (x, at))));
                    onset.call(slider_dragged(does, (x, at), x));
                },
                onmousemove: move |event| {
                    if let Some((does, pressed)) = *dragging.peek() {
                        onset.call(slider_dragged(does, pressed, event.element_coordinates().x));
                    }
                },
                onmouseup: move |_| dragging.set(None),
                ondoubleclick: move |event| {
                    event.stop_propagation();
                    if double.double_click(place, held(event.modifiers())) == Some(value_drag::Does::Reset) {
                        onset.call(home);
                    }
                },
                div { style: "position:absolute; left:0; right:0; top:6px; height:3px; border-radius:1.5px; background:#3a3c42; pointer-events:none;" }
                div { style: "position:absolute; left:0; width:{fill}px; top:6px; height:3px; border-radius:1.5px; background:#3b82f6; pointer-events:none;" }
                div { style: "position:absolute; left:{knob}px; top:2px; width:{KNOB}px; height:{KNOB}px; box-sizing:border-box; border-radius:5px; background:#e8e9ec; border:0.5px solid rgba(0,0,0,0.35); pointer-events:none;" }
            }
            if !readout.is_empty() {
                span { style: "flex:none; width:30px; font-size:11px; color:#8b9099; font-variant-numeric:tabular-nums;", "{readout}" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_drag_follows_the_pointer_and_a_fine_one_moves_ten_times_less_from_where_it_was() {
        let pressed = (10.0, 0.5);
        assert!(
            (slider_dragged(value_drag::Does::Adjust, pressed, 28.0) - 0.5).abs() < 1e-9,
            "under the pointer: 28 of 56 px"
        );
        let fine = slider_dragged(value_drag::Does::AdjustFine, pressed, 10.0 + TRAVEL);
        assert!((fine - 0.6).abs() < 1e-9, "a whole track's travel is a tenth of it: {fine}");
        assert_eq!(slider_dragged(value_drag::Does::Adjust, pressed, -40.0), 0.0, "kept on the track");
    }

    /// The whole song in view puts the knob near the left end, where a press
    /// on it zoomed in 1.75 times.
    #[test]
    fn a_press_on_the_knob_moves_nothing_and_a_drag_from_there_follows() {
        for at in [0.0, 0.1, 0.5, 1.0] {
            let middle = at * TRAVEL + KNOB / 2.0;
            for x in [middle - 4.0, middle, middle + 4.0] {
                for does in [value_drag::Does::Adjust, value_drag::Does::AdjustFine] {
                    assert_eq!(slider_dragged(does, (x, at), x), at, "{at}, pressed at {x}");
                }
            }
        }
        let held = (0.5 * TRAVEL + KNOB / 2.0 + 4.0, 0.5);
        let moved = slider_dragged(value_drag::Does::Adjust, held, held.0 + TRAVEL / 4.0);
        assert!((moved - 0.75).abs() < 1e-9, "as far as the pointer: {moved}");
        let elsewhere = slider_dragged(value_drag::Does::Adjust, (KNOB / 2.0 + TRAVEL, 0.1), KNOB / 2.0 + TRAVEL);
        assert!(
            (elsewhere - 1.0).abs() < 1e-9,
            "a press on the track brings the knob there: {elsewhere}"
        );
    }

    #[test]
    fn the_horizontal_slider_is_log_scaled_over_the_zoom_range() {
        assert!((zoom_to_slider(ZOOM_RANGE.0) - 0.0).abs() < 1e-9);
        assert!((zoom_to_slider(ZOOM_RANGE.1) - 1.0).abs() < 1e-9);
        for zoom in [5.0, 50.0, 500.0] {
            assert!((slider_to_zoom(zoom_to_slider(zoom)) - zoom).abs() < 1e-6, "{zoom} round-trips");
        }
    }

    #[test]
    fn the_rows_go_from_a_line_to_one_track_taking_most_of_the_lanes() {
        // Lanes 800 px tall, a row 80 px at 1: a 16 px line is 0.2, and one
        // track at 640 px (80% of the lanes) is 8.
        let range = rows_range(800.0, 80.0);
        assert!((range.0 - 0.2).abs() < 1e-9 && (range.1 - 8.0).abs() < 1e-9, "{range:?}");
        assert!((rows_to_slider(range.0, range) - 0.0).abs() < 1e-9);
        assert!(
            (rows_to_slider(range.1, range) - 1.0).abs() < 1e-9,
            "the slider's end: the next track's top still shows"
        );
        for rows in [0.5, 1.0, 4.0] {
            assert!(
                (slider_to_rows(rows_to_slider(rows, range), range) - rows).abs() < 1e-9,
                "{rows} round-trips"
            );
        }
        let short = rows_range(30.0, 80.0);
        assert!(short.1 >= short.0, "a tiny window: never a most under the least");
    }
}
