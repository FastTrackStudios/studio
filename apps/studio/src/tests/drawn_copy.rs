//! A look draws a copy of the window: its frames don't pass the offline
//! engine's time, only the window's do. Each of a drawn copy's frames once
//! rendered the live mix again, so a look at a mix slower than real time
//! never settled (Voyager, 2026-12-20).

use super::common::{Room, Window, advance, engine};
use crate::control::{Drawing, Drawn, Shows, draw};
use agent_socket::{Framing, TrackNamed};
use serde_json::Value;

#[test]
fn a_drawn_copy_renders_nothing_and_the_window_keeps_the_engines_time() {
    let engine = engine();
    let mut room = Room::new(engine.clone(), 0);
    let studio = room.join(1, "Ana");
    room.pump();
    let mut window = Window::open(studio, Some(room.hub.clone()));
    window.tick();
    window.tick();
    let before = engine.device_status().frames;
    assert!(before > 0, "the window's frames render what the clock says is due");

    advance(500.0);
    let screen = window.screen.clone();
    let drawn = window.dom.in_runtime(|| {
        draw(
            &screen.platform,
            &screen,
            Drawing {
                size: (1280, 800),
                density: 1.0,
            },
            Shows {
                picture: false,
                anchor: None,
                press: &[],
                framing: &Framing::default(),
                at: None,
            },
        )
    });
    drawn.expect("the copy is drawn");
    assert_eq!(engine.device_status().frames, before, "the drawn copy's frames rendered nothing");

    window.tick();
    assert!(
        engine.device_status().frames > before,
        "the window's next frame renders the time that passed"
    );
}

#[test]
fn five_hidden_performance_reports_make_no_window_mutations() {
    use dioxus::prelude::WritableExt as _;
    let mut room = Room::new(engine(), 0);
    let studio = room.join(1, "Editor");
    room.pump();
    let mut window = Window::open(studio, None);
    let mut meter = crate::meter::FrameMeter::new("desktop", 0.);
    meter.frame(0.);
    let mut perf = window.screen.perf;
    for second in 1..=5 {
        let report = meter.due(f64::from(second) * 1_000_000.).expect("a report");
        window.dom.in_runtime(|| perf.set(Some(report)));
        assert_eq!(window.dom.render_immediate_to_vec().edits.len(), 0);
    }
}

/// A window on the Edit screenset over a song of three tracks, two seconds
/// a bar, an item on each: Drums in bar 1, Bass in bar 9, Keys in bar 11.
fn three_tracks() -> (Room, Window) {
    use project::Project as _;
    let track = |id, name| track::Track::new(track::TrackId(id), name);
    let item = |id, on, bar: f64, name: &str| {
        let mut item = item::Item::new(item::ItemId(id), track::TrackId(on), "audio", (bar - 1.0) * 2.0, 2.0);
        item.name = name.into();
        item
    };
    let song = project::ProjectState::from_parts(
        [track(1, "Drums"), track(2, "Bass"), track(3, "Keys")],
        [item(11, 1, 1.0, "Fill"), item(12, 2, 9.0, "Line"), item(13, 3, 11.0, "Pad")],
    );
    let engine = engine();
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine, 0);
    let studio = room.join(1, "Ana");
    room.pump();
    let mut window = Window::open_sized(studio, Some(room.hub.clone()), "Edit", Some((1280, 800)));
    window.tick();
    window.tick();
    (room, window)
}

fn framed(window: &mut Window, framing: &Framing, at: Option<[f64; 2]>) -> Result<Drawn, String> {
    let screen = window.screen.clone();
    let drawing = Drawing {
        size: (1280, 800),
        density: 1.0,
    };
    let shows = Shows {
        picture: false,
        anchor: None,
        press: &[],
        framing,
        at,
    };
    window.dom.in_runtime(|| draw(&screen.platform, &screen, drawing, shows))
}

/// The names of what's drawn of `kind`, and its box.
fn drawn_of(drawn: &Drawn, kind: &str) -> Vec<(String, [f64; 4])> {
    let boxed = |rect: &Value| std::array::from_fn(|n| rect[n].as_f64().unwrap_or_default());
    drawn
        .elements
        .iter()
        .filter(|element| element["attrs"]["data-anchor"] == kind)
        .map(|element| {
            (
                element["attrs"]["data-name"].as_str().unwrap_or_default().to_owned(),
                boxed(&element["rect"]),
            )
        })
        .collect()
}

#[test]
fn a_look_frames_bars_and_tracks_and_the_window_stays_as_it_was() {
    let (_room, mut window) = three_tracks();
    let shown = |window: &Window| {
        let studio = window.screen.studio().borrow();
        (studio.timeline().clone(), studio.workspace().clone(), window.screen.screenset())
    };
    let before = shown(&window);
    let framing = Framing {
        view: Some("session".into()),
        span: Some(timeline::SpanAsk::Bars { first: 9, last: 12 }),
        tracks: Some(vec![TrackNamed::Name("bass".into()), TrackNamed::Id(3)]),
        theme: Some("fts".into()),
    };
    let drawn = framed(&mut window, &framing, None).expect("the view is drawn");

    assert_eq!(drawn.screenset.as_deref(), Some("Session"));
    let names = |kind| drawn_of(&drawn, kind).into_iter().map(|(name, _)| name).collect::<Vec<_>>();
    assert_eq!(names("lane"), ["Bass", "Keys"], "the tracks asked for, alone");
    let items = drawn_of(&drawn, "item");
    assert_eq!(items.len(), 2, "{items:?}");
    let [_, _, lanes, _] = drawn_of(&drawn, "lane")[0].1;
    for (name, [_, _, width, _]) in &items {
        assert!(
            (width / lanes - 0.25).abs() < 0.01,
            "{name}: a bar of the four is a quarter across: {width} of {lanes}"
        );
    }
    assert!(items[1].1[0] > items[0].1[0] + items[0].1[2], "bar 11 is right of bar 9's end");

    window.tick();
    assert_eq!(shown(&window), before, "the window's view, workspace and screenset");
}

#[test]
fn a_point_of_what_was_drawn_says_what_is_there_in_the_song() {
    let (_room, mut window) = three_tracks();
    let framing = Framing {
        span: Some(timeline::SpanAsk::Bars { first: 9, last: 12 }),
        ..Framing::default()
    };
    let drawn = framed(&mut window, &framing, None).expect("the view is drawn");
    let [x, y, w, h] = drawn_of(&drawn, "item")
        .into_iter()
        .find(|(name, _)| name == "Line")
        .expect("the bass's item")
        .1;

    let there = framed(&mut window, &framing, Some([x + w / 2.0, y + h / 2.0])).expect("the view is drawn");
    let under = there.under.expect("what's there");
    let ids: Vec<&str> = under["things"]
        .as_array()
        .expect("things")
        .iter()
        .filter_map(|thing| thing["anchor-id"].as_str())
        .collect();
    let place = |id: &str| ids.iter().position(|each| *each == id);
    assert!(place("item:12").is_some(), "{ids:?}");
    assert!(place("item:12") < place("lane:2"), "the item is over its lane: {ids:?}");
    assert!((under["seconds"].as_f64().expect("a time") - 17.0).abs() < 0.05, "{under}");
    assert_eq!(under["bar"]["bar"], 9);
    assert_eq!(under["bar"]["beat"], 3);
}

#[test]
fn a_look_at_what_isnt_there_is_refused_saying_what_is() {
    let (_room, mut window) = three_tracks();
    let mut why = |framing: &Framing| match framed(&mut window, framing, None) {
        Ok(_) => panic!("drawn: {framing:?}"),
        Err(why) => why,
    };
    let view = why(&Framing {
        view: Some("Nowhere".into()),
        ..Framing::default()
    });
    assert!(view.contains("Session") && view.contains("Mix"), "{view}");
    let track = why(&Framing {
        tracks: Some(vec![TrackNamed::Name("Tuba".into())]),
        ..Framing::default()
    });
    assert_eq!(track, "the song has no track called Tuba");
    let span = why(&Framing {
        view: Some("Mix".into()),
        span: Some(timeline::SpanAsk::Seconds { from: 1.0, to: 2.0 }),
        ..Framing::default()
    });
    assert!(span.starts_with("Mix has no arrangement"), "{span}");
    let theme = why(&Framing {
        theme: Some("no-such-pack".into()),
        ..Framing::default()
    });
    assert!(theme.contains("no-such-pack"), "{theme}");
}

#[test]
fn the_views_there_are_say_what_can_be_framed_in_them() {
    let (_room, window) = three_tracks();
    let said = crate::framed::views(window.screen.studio().borrow().workspace(), None);
    let of = |name: &str| {
        said["views"]
            .as_array()
            .expect("views")
            .iter()
            .find(|view| view["view"] == name)
            .cloned()
    };
    let edit = of("Edit").expect("Edit");
    assert_eq!((&edit["span"], &edit["tracks"]), (&Value::Bool(true), &Value::Bool(true)));
    let mix = of("Mix").expect("Mix");
    assert_eq!((&mix["span"], &mix["tracks"]), (&Value::Bool(false), &Value::Bool(true)));
    assert_eq!(said["themes"][0], "fts");
}
