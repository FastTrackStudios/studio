//! An agent's pointer on the mixer: a target placed in the strips'
//! coordinates (a window point, an anchor, a control found by its strip),
//! and back in the window, as pure functions.

use tool::{Anchor, Geometry, Point, Rect, Value};

use crate::remote::{Aim, in_window, place};

/// Two strips 80 wide, scrolled 40 along: Bass (track 2) and Keys (track 5).
fn mixer() -> Geometry {
    let strip = |n: f64, guid: &str, name: &str, track: f64| {
        Anchor::new(
            format!("strip:{guid}"),
            "strip",
            Rect {
                x: n * 80.0,
                y: 0.0,
                w: 80.0,
                h: 300.0,
            },
        )
        .with("name", Value::Text(name.into()))
        .with("track", Value::Num(track))
    };
    let fader = |n: f64, guid: &str| {
        Anchor::new(
            format!("strip:{guid}@fader"),
            "strip@fader",
            Rect {
                x: n * 80.0 + 30.0,
                y: 100.0,
                w: 20.0,
                h: 150.0,
            },
        )
        .inside(format!("strip:{guid}"))
    };
    Geometry {
        view: "mixer".into(),
        visible: Rect {
            x: 40.0,
            y: 0.0,
            w: 200.0,
            h: 300.0,
        },
        anchors: vec![
            strip(0.0, "a", "Bass", 2.0),
            fader(0.0, "a"),
            strip(1.0, "b", "Keys", 5.0),
            fader(1.0, "b"),
        ],
        ..Geometry::default()
    }
}

#[test]
fn a_control_is_found_by_its_strips_name_or_track() {
    let geometry = mixer();
    let find = |kind: &str, field: &str, value: &str| {
        place(
            &geometry,
            &Aim::Find {
                kind: kind.into(),
                field: field.into(),
                value: value.into(),
            },
            (0.0, 0.0),
        )
    };
    assert_eq!(find("mixer.fader", "track", "Bass"), Some(Point { x: 40.0, y: 175.0 }));
    assert_eq!(find("mixer.fader", "track", "keys"), Some(Point { x: 120.0, y: 175.0 }), "any case");
    assert_eq!(
        find("mixer.fader", "track", "5"),
        Some(Point { x: 120.0, y: 175.0 }),
        "by the track's number"
    );
    assert_eq!(find("mixer.strip", "name", "Bass"), Some(Point { x: 40.0, y: 150.0 }));
    assert_eq!(find("mixer.mute", "track", "Bass"), None, "not drawn");
    assert_eq!(find("mixer.fader", "track", "Drums"), None, "no such strip");
    assert_eq!(find("item", "track", "Bass"), None, "not the mixer's");
}

#[test]
fn a_window_point_is_placed_against_the_strips_box_and_its_scroll() {
    let geometry = mixer();
    let origin = (100.0, 500.0);
    let at = place(&geometry, &Aim::Window { x: 110.0, y: 520.0 }, origin).expect("placed");
    assert_eq!(at, Point { x: 50.0, y: 20.0 }, "10 into the box, 40 scrolled");
    assert_eq!(in_window(&geometry, at, origin), (110.0, 520.0), "and back");
    assert_eq!(
        place(&geometry, &Aim::Anchor("strip:b@fader".into()), origin),
        Some(Point { x: 120.0, y: 175.0 })
    );
}

#[test]
fn only_the_mixers_targets_are_the_mixers_whatever_is_under_them() {
    assert!(
        Aim::Find {
            kind: "mixer.fader".into(),
            field: "track".into(),
            value: "Bass".into()
        }
        .is_the_mixers()
    );
    assert!(Aim::Anchor("strip:a@pan".into()).is_the_mixers());
    assert!(!Aim::Anchor("item:3".into()).is_the_mixers());
    assert!(!Aim::Window { x: 1.0, y: 1.0 }.is_the_mixers(), "a point is whoever's under it");
}
