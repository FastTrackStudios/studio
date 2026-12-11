use action_call::{Call, Value};

use crate::{
    SurfaceError, builtin,
    document::{Element, Kind, Place, Style, Surface},
    edit::Edit,
    press::Press,
    readings::{Reading, Readings, unknown_paths},
    template::{Colour, Condition, Template, holds},
};

fn readings() -> Readings {
    let mut readings = Readings::default();
    readings.set("song.title", Reading::Text("Silent Night".into()));
    readings.set("song.remaining", Reading::Number(125.4));
    readings.set("song.progress", Reading::Number(0.426));
    readings.set("transport.playing", Reading::Bool(true));
    readings.set("transport.bar", Reading::Number(12.0));
    readings.set("lighting.colour", Reading::Colour("#ff8800".into()));
    readings.set("section.name", Reading::Text("Verse".into()));
    readings
}

#[test]
fn every_builtin_surface_reads_and_names_only_known_paths() {
    for (name, text) in builtin::ALL {
        let surface = Surface::parse(text).unwrap_or_else(|why| panic!("{name}: {why}"));
        assert_eq!(surface.name, *name);
        assert!(!surface.elements.is_empty());
        assert_eq!(unknown_paths(&surface), Vec::<(String, String)>::new(), "{name}");
    }
}

#[test]
fn the_lighting_surface_has_the_desk_its_masters_and_the_live_readout() {
    let surface = Surface::parse(builtin::LIGHTING).unwrap();
    let kinds: Vec<&str> = surface.elements.iter().map(|element| element.kind.word()).collect();
    for kind in ["looks", "groups", "fader", "meter", "metronome", "song_progress", "current_measure"] {
        assert!(kinds.contains(&kind), "{kind} missing from {kinds:?}");
    }
    let go = surface.element("go").unwrap();
    assert!(matches!(&go.kind, Kind::Button { press: Some(press), .. } if press == "hand.go"));
}

#[test]
fn a_surface_round_trips_through_its_styx_text() {
    let surface = Surface::parse(builtin::LIGHTING).unwrap();
    let again = Surface::parse(&surface.to_styx().unwrap()).unwrap();
    assert_eq!(again, surface);
}

#[test]
fn a_template_reads_each_path_in_its_format() {
    let readings = readings();
    let t = |text: &str| Template::parse(text).unwrap().render(&readings);
    assert_eq!(t("${song.title}"), "Silent Night");
    assert_eq!(t("−${song.remaining | time}"), "−2:05");
    assert_eq!(t("${song.progress | percent} done"), "43% done");
    assert_eq!(t("bar ${transport.bar}"), "bar 12");
    assert_eq!(t("${section.name | upper}"), "VERSE");
    assert_eq!(t("${song.progress | places 1}"), "0.4");
    assert_eq!(t("[${nothing.here}]"), "[]", "a path not read now is written empty");
    assert_eq!(
        Template::parse("${song.title").unwrap_err(),
        SurfaceError::Unclosed {
            text: "${song.title".into()
        }
    );
    assert!(matches!(
        Template::parse("${a | sideways}"),
        Err(SurfaceError::UnknownFormat { .. })
    ));
}

#[test]
fn a_condition_is_a_path_its_negation_or_a_comparison() {
    let readings = readings();
    assert!(holds("transport.playing", &readings));
    assert!(!holds("!transport.playing", &readings));
    assert!(holds("transport.bar > 8", &readings));
    assert!(!holds("transport.bar < 8", &readings));
    assert!(holds("section.name == Verse", &readings));
    assert!(holds("section.name != Chorus", &readings));
    assert!(!holds("transport.recording", &readings), "a path not read is false");
    assert!(holds("!transport.recording", &readings));
    assert!(Condition::parse("two words").is_err());
}

#[test]
fn a_colour_is_a_token_css_or_a_reading() {
    let readings = readings();
    assert_eq!(Colour::read("accent", &readings), Colour::Token("accent".into()));
    assert_eq!(Colour::read("#112233", &readings), Colour::Css("#112233".into()));
    assert_eq!(Colour::read("${lighting.colour}", &readings), Colour::Css("#ff8800".into()));
}

#[test]
fn a_press_is_a_studio_do_line_with_its_readings_in() {
    let mut readings = readings();
    readings.set("value", Reading::Number(0.5));
    readings.set("each.column", Reading::Number(3.0));
    let press = Press::read(
        "playback.set_column_param column=${each.column} param=level value=${value}",
        &readings,
    )
    .unwrap();
    let want = Call::new("playback.set_column_param")
        .with("column", Value::Uint(3))
        .with("param", Value::Text("level".into()))
        .with("value", Value::Float(0.5));
    assert_eq!(press, Press::Run(want));
    assert_eq!(Press::read("hand.go", &readings).unwrap(), Press::Run(Call::new("hand.go")));
    assert_eq!(
        Press::read("var.toggle page", &readings).unwrap(),
        Press::Variable {
            name: "page".into(),
            to: None
        }
    );
    assert_eq!(
        Press::read("var.set page 2", &readings).unwrap(),
        Press::Variable {
            name: "page".into(),
            to: Some(Reading::Number(2.0))
        }
    );
    assert_eq!(Press::read("  ", &readings).unwrap_err(), SurfaceError::NoAction);
    assert!(matches!(
        Press::read("hand.go loud", &readings),
        Err(SurfaceError::BadArgument { .. })
    ));
}

fn label(id: &str, at: Place) -> Element {
    Element {
        id: id.into(),
        at,
        kind: Kind::Label { text: "hi".into() },
        visible: None,
        style: Style::default(),
    }
}

#[test]
fn edits_move_size_add_and_remove_and_keep_every_element_on_the_grid() {
    let surface = Surface::parse(builtin::TRANSPORT).unwrap();
    let at = Place { x: 1, y: 1, w: 2, h: 1 };
    let moved = surface.edit(&Edit::Place { id: "song".into(), at }).unwrap();
    assert_eq!(moved.element("song").unwrap().at, at);
    let off = Place { x: 11, y: 0, w: 2, h: 1 };
    assert_eq!(
        surface
            .edit(&Edit::Place {
                id: "song".into(),
                at: off
            })
            .unwrap_err(),
        SurfaceError::OffTheGrid { id: "song".into() }
    );
    assert_eq!(
        surface
            .edit(&Edit::Place {
                id: "song".into(),
                at: Place { w: 0, ..at }
            })
            .unwrap_err(),
        SurfaceError::OffTheGrid { id: "song".into() }
    );
    let id = surface.free_id(&Kind::Label { text: String::new() });
    assert_eq!(id, "label");
    let added = surface.edit(&Edit::Add { element: label(&id, at) }).unwrap();
    assert_eq!(added.elements.len(), surface.elements.len() + 1);
    assert_eq!(added.free_id(&Kind::Label { text: String::new() }), "label-2");
    assert_eq!(
        added.edit(&Edit::Add { element: label(&id, at) }).unwrap_err(),
        SurfaceError::ElementTwice { id: id.clone() }
    );
    let removed = added.edit(&Edit::Remove { id: id.clone() }).unwrap();
    assert_eq!(removed, surface);
    assert_eq!(
        surface.edit(&Edit::Remove { id: "nope".into() }).unwrap_err(),
        SurfaceError::NoSuchElement { id: "nope".into() }
    );
}

#[test]
fn a_surface_naming_an_unknown_path_is_told_which() {
    let mut surface = Surface::parse(builtin::TRANSPORT).unwrap();
    surface.elements.push(Element {
        kind: Kind::Label {
            text: "${song.colour} ${var.page}".into(),
        },
        ..label("odd", Place { x: 0, y: 0, w: 1, h: 1 })
    });
    assert_eq!(
        unknown_paths(&surface),
        vec![
            ("odd".to_owned(), "song.colour".to_owned()),
            ("odd".to_owned(), "var.page".to_owned())
        ]
    );
}

#[test]
fn a_surface_with_two_elements_of_one_name_is_refused() {
    let text = "name X\ngrid {columns 2, rows 2}\nelements (\n{id a, at {x 0, y 0, w 1, h 1}, kind @panel}\n{id a, at {x 1, y 1, w 1, h 1}, kind @panel}\n)";
    assert_eq!(Surface::parse(text).unwrap_err(), SurfaceError::ElementTwice { id: "a".into() });
    let none = "name X\ngrid {columns 0, rows 2}\nelements ()";
    assert_eq!(Surface::parse(none).unwrap_err(), SurfaceError::NoGrid);
}
