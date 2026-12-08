use action_call::{Call, Value};
use dioxus::prelude::*;
use screen_surface::{
    builtin,
    document::{Grid, Place, Surface},
    readings::{Reading, Readings, Record},
};

use crate::{
    Palette, SurfaceView,
    model::{Cells, GAP, columns, entry_press, fader_fill, fader_value, move_readings, seek_press, song_press, starting},
};

fn record(fields: &[(&str, Reading)]) -> Record {
    fields
        .iter()
        .map(|(field, reading)| ((*field).to_owned(), reading.clone()))
        .collect()
}

/// A show's desk, a rig, a song and a set, as the window would read them.
fn readings() -> Readings {
    let mut r = Readings::default();
    r.set("song.title", Reading::Text("Silent Night".into()));
    r.set("song.progress", Reading::Number(0.25));
    r.set("song.start", Reading::Number(10.0));
    r.set("song.length", Reading::Number(200.0));
    r.set("transport.playing", Reading::Bool(true));
    r.set("transport.bar", Reading::Number(9.0));
    r.set("transport.beat", Reading::Number(3.0));
    r.set("transport.beats_in_bar", Reading::Number(4.0));
    r.set("lighting.cue", Reading::Text("Verse warm".into()));
    r.set("lighting.colour", Reading::Colour("#ff8800".into()));
    r.set(
        "lighting.columns",
        Reading::list(vec![
            record(&[
                ("column", Reading::Number(1.0)),
                ("name", Reading::Text("Wash colour".into())),
                ("family", Reading::Text("colour".into())),
            ]),
            record(&[
                ("column", Reading::Number(2.0)),
                ("name", Reading::Text("Movers FX".into())),
                ("family", Reading::Text("fx".into())),
            ]),
        ]),
    );
    r.set(
        "lighting.entries",
        Reading::list(vec![
            record(&[
                ("column", Reading::Number(1.0)),
                ("entry", Reading::Number(1.0)),
                ("name", Reading::Text("Red".into())),
                ("live", Reading::Bool(true)),
            ]),
            record(&[
                ("column", Reading::Number(1.0)),
                ("entry", Reading::Number(2.0)),
                ("name", Reading::Text("Blue".into())),
            ]),
            record(&[
                ("column", Reading::Number(2.0)),
                ("entry", Reading::Number(1.0)),
                ("name", Reading::Text("Strobe".into())),
                ("flash", Reading::Bool(true)),
            ]),
        ]),
    );
    r.set(
        "lighting.groups",
        Reading::list(vec![record(&[
            ("name", Reading::Text("Wash".into())),
            ("colour", Reading::Colour("#cc2200".into())),
            ("level", Reading::Number(0.8)),
        ])]),
    );
    r.set(
        "setlist.songs",
        Reading::list(vec![record(&[
            ("title", Reading::Text("Silent Night".into())),
            ("entry", Reading::Number(4.0)),
            ("current", Reading::Bool(true)),
        ])]),
    );
    r
}

#[test]
fn an_element_is_drawn_on_its_cells_less_the_gap() {
    let cells = Cells {
        width: 2400.0,
        height: 1600.0,
        grid: Grid { columns: 24, rows: 16 },
    };
    let r = cells.rect(Place { x: 2, y: 3, w: 4, h: 2 });
    assert_eq!(
        (r.left, r.top, r.width, r.height),
        (200.0 + GAP / 2.0, 300.0 + GAP / 2.0, 400.0 - GAP, 200.0 - GAP)
    );
    assert_eq!(cells.cell_at(250.0, 399.0), (2, 3));
    assert_eq!(cells.cell_at(-5.0, 99_999.0), (0, 15), "a point off the pane is the nearest cell");
}

#[test]
fn a_fader_is_max_at_the_top_and_min_at_the_bottom() {
    assert_eq!(fader_value(0.0, 100.0, 0.25, 4.0), 4.0);
    assert_eq!(fader_value(100.0, 100.0, 0.25, 4.0), 0.25);
    assert_eq!(fader_value(50.0, 100.0, 0.0, 10.0), 5.0);
    assert_eq!(fader_value(-30.0, 100.0, 0.0, 1.0), 1.0, "past the top is the top");
    assert_eq!(fader_fill(5.0, 0.0, 10.0), 0.5);
    assert_eq!(fader_fill(20.0, 0.0, 10.0), 1.0);
}

#[test]
fn a_master_fader_moves_every_column_with_its_value() {
    let readings = readings();
    let each = move_readings(&readings, 0.5, Some("lighting.columns"));
    assert_eq!(each.len(), 2);
    assert_eq!(each[1].number("each.column"), Some(2.0));
    assert_eq!(each[1].number("value"), Some(0.5));
    assert_eq!(move_readings(&readings, 0.5, None).len(), 1, "no each: one move");
}

#[test]
fn a_desk_entry_latches_on_the_press_and_a_flash_is_held_to_the_letting_go() {
    let readings = readings();
    let desk = columns(readings.list("lighting.columns"), readings.list("lighting.entries"), &[]);
    assert_eq!(desk.len(), 2);
    let red = &desk[0].entries[0];
    assert_eq!(
        entry_press(red, true),
        Some(
            Call::new("playback.select_entry")
                .with("column", Value::Uint(1))
                .with("entry", Value::Uint(1))
        )
    );
    assert_eq!(entry_press(red, false), None);
    let strobe = &desk[1].entries[0];
    let flash = |down| {
        Call::new("playback.flash_entry")
            .with("column", Value::Uint(2))
            .with("entry", Value::Uint(1))
            .with("down", Value::Bool(down))
    };
    assert_eq!(
        (entry_press(strobe, true), entry_press(strobe, false)),
        (Some(flash(true)), Some(flash(false)))
    );
    assert_eq!(
        columns(
            readings.list("lighting.columns"),
            readings.list("lighting.entries"),
            &["fx".to_owned()]
        )
        .len(),
        1,
        "a family filter keeps its columns"
    );
}

#[test]
fn a_song_press_loads_it_and_a_progress_press_goes_there() {
    let readings = readings();
    let song = &readings.list("setlist.songs")[0];
    assert_eq!(
        song_press(song),
        Some(Call::new("perform.go_to_song").with("entry", Value::Uint(4)))
    );
    assert_eq!(
        seek_press(&readings, 0.5),
        Some(Call::new("transport.seek").with("seconds", Value::Float(110.0)))
    );
}

#[test]
fn a_surfaces_variables_start_as_written() {
    let surface = Surface::parse(builtin::LIGHTING).unwrap();
    let vars = starting(&surface.variables);
    assert_eq!(vars.number("var.intensity"), Some(1.0));
    assert_eq!(vars.number("var.fade"), Some(0.0));
}

#[derive(Props, Clone, PartialEq)]
struct Shown {
    surface: Surface,
    readings: Readings,
}

#[allow(non_snake_case)]
fn Host(props: Shown) -> Element {
    let run = use_callback(|_: Call| Ok::<(), String>(()));
    rsx! { SurfaceView { surface: props.surface, readings: props.readings, palette: Palette::default(), run } }
}

fn drawn(surface: Surface, readings: Readings) -> String {
    let mut dom = VirtualDom::new_with_props(Host, Shown { surface, readings });
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn the_lighting_surface_draws_its_desk_rig_cue_and_masters_from_the_readings() {
    let html = drawn(Surface::parse(builtin::LIGHTING).unwrap(), readings());
    for want in [
        "data-surface=\"Lighting\"",
        "Silent Night",
        "Verse warm",
        "data-entry=\"Red\" data-live=\"true\"",
        "data-entry=\"Blue\" data-live=\"false\"",
        "data-group=\"Wash\"",
        "#cc2200",
        "data-element=\"intensity\"",
        "data-element=\"go\"",
        "9.3",
        "data-beat=\"3\" data-on=\"true\"",
        "background:#ff8800",
    ] {
        assert!(html.contains(want), "{want} not drawn in {html}");
    }
    assert!(
        !html.contains("data-element=\"hand\""),
        "the hand panel shows only while something is held by hand"
    );
}

#[test]
fn the_transport_surface_draws_its_presets() {
    let html = drawn(Surface::parse(builtin::TRANSPORT).unwrap(), readings());
    for want in ["data-element=\"next\"", "data-song=\"Silent Night\"", "data-lit=\"true\""] {
        assert!(html.contains(want), "{want} not drawn");
    }
}
