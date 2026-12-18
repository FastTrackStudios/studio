//! Every action and every refusal, with plain values.

use item::ItemId;

use crate::{Camera, GRID, MidiEditorAction as A, MidiEditorError, MidiView};

fn camera(item: u64) -> Camera {
    Camera {
        item: ItemId(item),
        zoom: 80.0,
        row: 12.0,
        left: 0.0,
        top: 96.0,
    }
}

#[test]
fn an_editor_opens_on_a_sixteenth_grid_snapping_on_the_first_lane_fitted() {
    let view = MidiView::default();
    assert_eq!((view.grid, view.snap, view.lane, view.camera), (GRID, true, 0, None));
}

#[test]
fn the_grid_is_set_and_a_grid_under_a_tick_is_refused() {
    let view = MidiView::default();
    assert_eq!(view.apply(&A::SetMidiGrid { ticks: 480 }).map(|v| v.grid), Ok(480));
    assert_eq!(view.apply(&A::SetMidiGrid { ticks: 0 }), Err(MidiEditorError::NoGrid));
    assert_eq!(view.apply(&A::SetMidiGrid { ticks: -240 }), Err(MidiEditorError::NoGrid));
}

#[test]
fn snap_is_set_and_toggled() {
    let view = MidiView::default();
    assert!(!view.apply(&A::SetMidiSnap { on: false }).expect("set").snap);
    assert!(!view.apply(&A::ToggleMidiSnap).expect("off").snap);
    assert!(
        view.apply(&A::ToggleMidiSnap)
            .and_then(|v| v.apply(&A::ToggleMidiSnap))
            .expect("on again")
            .snap
    );
}

#[test]
fn a_lane_is_shown_by_index_or_the_next() {
    let view = MidiView::default();
    assert_eq!(view.apply(&A::ShowMidiLane { index: 2 }).map(|v| v.lane), Ok(2));
    assert_eq!(
        view.apply(&A::NextMidiLane).and_then(|v| v.apply(&A::NextMidiLane)).map(|v| v.lane),
        Ok(2)
    );
    let last = MidiView { lane: u32::MAX, ..view };
    assert_eq!(
        last.apply(&A::NextMidiLane).map(|v| v.lane),
        Ok(0),
        "the editor wraps it anyway; the count never overflows"
    );
}

#[test]
fn a_camera_is_set_on_its_item_and_cleared_to_fit() {
    let view = MidiView::default()
        .apply(&A::SetMidiCamera { camera: Some(camera(7)) })
        .expect("set");
    assert_eq!(view.camera_on(ItemId(7)), Some(camera(7)));
    assert_eq!(view.camera_on(ItemId(8)), None, "another item opens fitted");
    assert_eq!(view.apply(&A::SetMidiCamera { camera: None }).map(|v| v.camera), Ok(None));
}

#[test]
fn a_camera_that_cannot_be_looked_through_is_refused() {
    let view = MidiView::default();
    for bad in [
        Camera { zoom: 0.0, ..camera(1) },
        Camera { row: -1.0, ..camera(1) },
        Camera { left: -10.0, ..camera(1) },
        Camera {
            top: f64::NAN,
            ..camera(1)
        },
    ] {
        assert_eq!(
            view.apply(&A::SetMidiCamera { camera: Some(bad) }),
            Err(MidiEditorError::NoSuchCamera),
            "{bad:?}"
        );
    }
}

#[test]
fn actions_read_as_json_by_name() {
    let read: A = serde_json::from_str(r#"{"action": "set_midi_grid", "ticks": 480}"#).expect("reads");
    assert_eq!(read, A::SetMidiGrid { ticks: 480 });
    let read: A = serde_json::from_str(r#"{"action": "set_midi_camera"}"#).expect("no camera: fitted");
    assert_eq!(read, A::SetMidiCamera { camera: None });
    let view: MidiView = serde_json::from_str("{}").expect("every field has a default");
    assert_eq!(view, MidiView::default());
}
