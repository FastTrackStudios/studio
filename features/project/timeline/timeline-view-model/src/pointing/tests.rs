use tool::{Anchor, Axis, Rect, Value};

use super::*;

/// 100 pixels a second; two lanes 70 tall (Bass drawn above Guitar), the
/// ruler 24 tall above them, bar 2 at 2 s, an item on Bass.
fn geometry() -> Geometry {
    let r = |x, y, w, h| Rect { x, y, w, h };
    Geometry {
        view: "arrangement".into(),
        anchors: vec![
            Anchor::new("lane:1", "lane", r(0.0, 70.0, 2000.0, 70.0))
                .with("track", Value::Num(1.0))
                .with("name", Value::Text("Guitar".into())),
            Anchor::new("lane:2", "lane", r(0.0, 0.0, 2000.0, 70.0))
                .with("track", Value::Num(2.0))
                .with("name", Value::Text("Bass".into())),
            Anchor::new("ruler", "ruler", r(0.0, -24.0, 2000.0, 24.0)),
            Anchor::new("bar:2", "bar", r(200.0, -24.0, 200.0, 24.0)).with("bar", Value::Num(2.0)),
            Anchor::new("item:10", "item", r(100.0, 1.0, 300.0, 68.0))
                .inside("lane:2")
                .with("name", Value::Text("Riff".into())),
        ],
        axes: vec![Axis {
            along: Along::X,
            unit: "seconds".into(),
            points: vec![(0.0, 0.0), (100.0, 1.0)],
        }],
        ..Geometry::default()
    }
}

fn placed(words: &str) -> Point {
    let target = Target::parse(words).expect("reads");
    in_lanes(&geometry(), &target).expect("placed").expect("in the lanes")
}

#[test]
fn window_pixels_are_placed_already() {
    assert_eq!(Target::parse("640, 380"), Ok(Target::Window { x: 640.0, y: 380.0 }));
    assert_eq!(in_lanes(&geometry(), &Target::Window { x: 1.0, y: 2.0 }), Ok(None));
}

#[test]
fn a_time_on_a_track_is_its_lanes_middle_at_that_time() {
    // Track 1 is the lane drawn first (Bass, at the top), whatever its id.
    assert_eq!(placed("t=8.5,track=1"), Point { x: 850.0, y: 35.0 });
    assert_eq!(placed("t=2s,track=Guitar"), Point { x: 200.0, y: 105.0 });
    assert_eq!(
        placed("t=0,track=guitar,down=0"),
        Point { x: 0.0, y: 70.0 },
        "a name in any case, at the lane's top"
    );
}

#[test]
fn a_bar_on_the_ruler_is_its_start() {
    assert_eq!(placed("bar=2,ruler"), Point { x: 200.0, y: -12.0 });
}

#[test]
fn an_anchor_is_its_middle_by_id_or_by_a_field() {
    assert_eq!(placed("item:10"), Point { x: 250.0, y: 35.0 });
    assert_eq!(placed("item[name=Riff]"), Point { x: 250.0, y: 35.0 });
    assert_eq!(placed("lane[track=1]"), Point { x: 1000.0, y: 105.0 });
}

#[test]
fn what_the_view_doesnt_draw_is_refused_with_what_it_does() {
    let refused = |words: &str| in_lanes(&geometry(), &Target::parse(words).expect("reads")).expect_err("refused").0;
    assert!(refused("t=1,track=3").contains("2 lanes are drawn"));
    assert!(refused("t=1,track=0").contains("no track 0"));
    assert!(refused("item:99").contains("item:99"));
    assert!(refused("bar=9,ruler").contains("bar 9"));
    assert!(refused("t=1,track=Keys").contains("Keys"));
}

#[test]
fn half_said_times_are_refused_as_words() {
    assert!(Target::parse("t=1").is_err(), "no track");
    assert!(Target::parse("track=2").is_err(), "no time");
    assert!(Target::parse("t=soon,track=2").is_err());
    assert!(Target::parse("").is_err());
}

#[test]
fn a_lanes_point_is_placed_in_the_window_as_the_mouse_would_be() {
    // The lanes' corner at (300, 120) in the window, scrolled 50 across and 20 down.
    let (lanes, scrolled) = ((300.0, 120.0), (50.0, 20.0));
    assert_eq!(in_window(Point { x: 850.0, y: 35.0 }, lanes, scrolled), (1100.0, 135.0));
    // The track panel (left) and the ruler (above) don't scroll.
    assert_eq!(in_window(Point { x: -40.0, y: -12.0 }, lanes, scrolled), (260.0, 108.0));
}

#[test]
fn a_path_ends_where_it_goes_in_even_steps() {
    assert_eq!(
        path((0.0, 0.0), (100.0, 40.0), 4),
        [(25.0, 10.0), (50.0, 20.0), (75.0, 30.0), (100.0, 40.0)]
    );
    assert_eq!(path((5.0, 5.0), (9.0, 9.0), 0), [(9.0, 9.0)], "no steps is one");
}
