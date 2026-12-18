//! An agent's pointer on the MIDI editor: a target placed in the editor's
//! pixels (a window point, an anchor, a note, an empty place, a stem), as
//! pure functions.

use tool::{Along, Anchor, Axis, Geometry, Point, Rect, Value};

use crate::remote::{Aim, in_window, place};

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { x, y, w, h }
}

/// Rows of 60 (C4, y 100) and 64 (E4, y 52), 12 tall; a quarter note 96
/// pixels from x 56; bars 1 and 3 on the ruler; note 7 (C4, bar 1, beats
/// 0 to 1) and note 8 (E4, bar 3) with their stems.
fn editor() -> Geometry {
    let row = |pitch: f64, name: &str, y: f64| {
        Anchor::new(format!("row:{pitch}"), "roll-row", rect(56.0, y, 900.0, 12.0))
            .with("roll_row", Value::Num(pitch))
            .with("key_name", Value::Text(name.into()))
    };
    let note = |id: f64, pitch: f64, name: &str, bar: f64, x: f64, y: f64| {
        Anchor::new(format!("note:{id}"), "note", rect(x, y, 96.0, 12.0))
            .with("note", Value::Num(id))
            .with("note_name", Value::Text(name.into()))
            .with("pitch", Value::Num(pitch))
            .with("note_bar", Value::Num(bar))
    };
    let stem = |id: f64, x: f64| Anchor::new(format!("stem:{id}"), "stem", rect(x - 2.0, 700.0, 4.0, 40.0)).with("stem", Value::Num(id));
    Geometry {
        view: "midi-editor".into(),
        anchors: vec![
            Anchor::new("midi-editor", "midi-editor", rect(0.0, 0.0, 956.0, 800.0)),
            Anchor::new("beat:1.1", "beat", rect(56.0, 28.0, 1.0, 24.0)),
            Anchor::new("beat:3.1", "beat", rect(824.0, 28.0, 1.0, 24.0)),
            Anchor::new("beat:3.2", "beat", rect(920.0, 28.0, 1.0, 24.0)),
            row(64.0, "E4", 52.0),
            row(60.0, "C4", 100.0),
            note(7.0, 60.0, "C4", 1.0, 56.0, 100.0),
            note(8.0, 64.0, "E4", 3.0, 824.0, 52.0),
            stem(7.0, 56.0),
            stem(8.0, 824.0),
        ],
        axes: vec![Axis {
            along: Along::X,
            unit: "ticks".into(),
            points: vec![(56.0, 0.0), (152.0, crate::model::TPQ)],
        }],
        ..Geometry::default()
    }
}

fn find(kind: &str, inside: &str) -> Aim {
    Aim::find(kind, inside)
}

#[test]
fn a_note_is_found_by_its_pitch_its_name_or_its_bar() {
    let geometry = editor();
    let c4 = Point { x: 104.0, y: 106.0 };
    assert_eq!(place(&geometry, &find("midi.note", "pitch=60"), (0.0, 0.0)), Ok(c4));
    assert_eq!(place(&geometry, &find("midi.note", "pitch=C4"), (0.0, 0.0)), Ok(c4));
    assert_eq!(
        place(&geometry, &find("midi.note", "pitch=64, at=bar 3"), (0.0, 0.0)),
        Ok(Point { x: 872.0, y: 58.0 })
    );
    assert_eq!(
        place(&geometry, &find("midi.note", "note=8"), (0.0, 0.0)),
        Ok(Point { x: 872.0, y: 58.0 })
    );
    assert!(
        place(&geometry, &find("midi.note", "pitch=60,at=bar 3"), (0.0, 0.0)).is_err(),
        "no C4 in bar 3"
    );
}

#[test]
fn an_empty_place_is_a_pitchs_row_at_a_time_and_never_on_a_note() {
    let geometry = editor();
    assert_eq!(
        place(&geometry, &find("midi.empty", "pitch=64,t=2.5"), (0.0, 0.0)),
        Ok(Point { x: 296.0, y: 58.0 }),
        "two and a half quarter notes in"
    );
    assert_eq!(
        place(&geometry, &find("midi.empty", "pitch=C4,beat=3.2"), (0.0, 0.0)),
        Ok(Point { x: 920.0, y: 106.0 })
    );
    assert_eq!(
        place(&geometry, &find("midi.empty", "pitch=60,at=bar 3"), (0.0, 0.0)),
        Ok(Point { x: 824.0, y: 106.0 })
    );
    let refused = place(&geometry, &find("midi.empty", "pitch=60,t=0.5"), (0.0, 0.0));
    assert!(refused.as_ref().is_err_and(|why| why.contains("note:7")), "{refused:?}");
    assert!(place(&geometry, &find("midi.empty", "t=1"), (0.0, 0.0)).is_err(), "no pitch");
    assert!(
        place(&geometry, &find("midi.empty", "pitch=60,bar=9"), (0.0, 0.0)).is_err(),
        "bar 9 isn't drawn"
    );
}

#[test]
fn a_velocity_is_its_notes_stem_near_its_top() {
    let geometry = editor();
    assert_eq!(
        place(&geometry, &find("midi.velocity", "note=7"), (0.0, 0.0)),
        Ok(Point { x: 56.0, y: 702.0 })
    );
    assert_eq!(
        place(&geometry, &find("midi.velocity", "note=E4"), (0.0, 0.0)),
        Ok(Point { x: 824.0, y: 702.0 })
    );
}

#[test]
fn a_window_point_and_an_anchor_are_placed_against_the_editors_corner() {
    let geometry = editor();
    let origin = (300.0, 400.0);
    assert_eq!(
        place(&geometry, &Aim::Window { x: 404.0, y: 506.0 }, origin),
        Ok(Point { x: 104.0, y: 106.0 })
    );
    assert_eq!(in_window(Point { x: 104.0, y: 106.0 }, origin), (404.0, 506.0), "and back");
    assert_eq!(
        place(&geometry, &Aim::Anchor("note:7".into()), origin),
        Ok(Point { x: 104.0, y: 106.0 })
    );
    assert_eq!(
        place(&geometry, &Aim::Anchor("midi:row:64".into()), origin),
        Ok(Point { x: 506.0, y: 58.0 })
    );
    assert_eq!(
        place(&geometry, &find("midi.row", "pitch=E4"), origin),
        Ok(Point { x: 506.0, y: 58.0 })
    );
    assert!(place(&geometry, &Aim::Anchor("note:99".into()), origin).is_err());
}

#[test]
fn what_names_the_editors_is_the_editors() {
    assert!(find("midi.note", "pitch=60").is_the_editors());
    assert!(Aim::Anchor("note:7@end".into()).is_the_editors());
    assert!(Aim::Anchor("midi:ruler".into()).is_the_editors());
    assert!(!Aim::Anchor("item:110".into()).is_the_editors());
    assert!(!Aim::Anchor("ruler".into()).is_the_editors(), "the arrangement's ruler");
    assert!(!find("mixer.fader", "track=Bass").is_the_editors());
    assert!(!Aim::Window { x: 1.0, y: 2.0 }.is_the_editors(), "a point is whoever's under it");
}
