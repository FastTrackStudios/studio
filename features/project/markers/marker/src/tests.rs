extern crate std;
use std::{string::ToString, vec, vec::Vec};

use super::{MarkerAction::*, *};

fn id(n: u64) -> MarkId {
    MarkId(n)
}

/// A count-in marker (1) at 0 and an end marker (2) at 90; a verse (10)
/// from 8 to 24 and a chorus (11) from 24 to 40.
fn song() -> Marks {
    Marks::from_parts(
        [Marker::new(id(2), 90.0, "=END"), Marker::new(id(1), 0.0, "COUNT-IN")],
        [
            Region::new(id(11), 24.0, 40.0, "Chorus 1"),
            Region::new(id(10), 8.0, 24.0, "Verse 1"),
        ],
        [],
    )
}

fn marker_ids(marks: &Marks) -> Vec<u64> {
    marks.markers().iter().map(|marker| marker.id.0).collect()
}

fn region_ids(marks: &Marks) -> Vec<u64> {
    marks.regions().iter().map(|region| region.id.0).collect()
}

#[test]
fn each_list_is_in_time_order() {
    assert_eq!((marker_ids(&song()), region_ids(&song())), (vec![1, 2], vec![10, 11]));
    let at: Vec<u64> = song().regions_at(24.0).map(|region| region.id.0).collect();
    assert_eq!(at, [11], "a region holds its start, not its end");
}

#[test]
fn add_marker_puts_it_in_time_order() {
    let added = song()
        .apply(&AddMarker {
            marker: Marker::new(id(3), 30.0, "Hit"),
        })
        .unwrap();
    assert_eq!(marker_ids(&added), [1, 3, 2]);
}

#[test]
fn add_marker_is_refused_for_a_taken_id_or_a_place_that_isnt_a_time() {
    assert_eq!(
        song().apply(&AddMarker {
            marker: Marker::new(id(10), 3.0, "x")
        }),
        Err(MarkerError::MarkExists { id: id(10) }),
        "ids are shared with regions"
    );
    assert!(matches!(
        song().apply(&AddMarker {
            marker: Marker::new(id(3), f64::NAN, "x")
        }),
        Err(MarkerError::NotATime { .. })
    ));
}

#[test]
fn remove_marker() {
    assert_eq!(marker_ids(&song().apply(&RemoveMarker { id: id(1) }).unwrap()), [2]);
    assert_eq!(
        song().apply(&RemoveMarker { id: id(10) }),
        Err(MarkerError::NoSuchMarker { id: id(10) })
    );
}

#[test]
fn move_marker_reorders() {
    let moved = song().apply(&MoveMarker { id: id(1), at: 100.0 }).unwrap();
    assert_eq!((marker_ids(&moved), moved.marker(id(1)).unwrap().at), (vec![2, 1], 100.0));
    assert_eq!(
        song().apply(&MoveMarker { id: id(9), at: 1.0 }),
        Err(MarkerError::NoSuchMarker { id: id(9) })
    );
    assert_eq!(
        song().apply(&MoveMarker {
            id: id(1),
            at: f64::INFINITY
        }),
        Err(MarkerError::NotATime { at: f64::INFINITY })
    );
}

#[test]
fn rename_colour_and_lane_a_marker() {
    let renamed = song()
        .apply(&RenameMarker {
            id: id(2),
            name: "END".to_string(),
        })
        .unwrap();
    assert_eq!(renamed.marker(id(2)).unwrap().name, "END");
    let red = song()
        .apply(&SetMarkerColor {
            id: id(2),
            color: Some(0xff0000),
        })
        .unwrap();
    assert_eq!(red.marker(id(2)).unwrap().color, Some(0xff0000));
    let laned = song().apply(&SetMarkerLane { id: id(2), lane: Some(1) }).unwrap();
    assert_eq!(laned.marker(id(2)).unwrap().lane, Some(1));
    for action in [
        RenameMarker {
            id: id(9),
            name: "x".to_string(),
        },
        SetMarkerColor { id: id(9), color: None },
        SetMarkerLane { id: id(9), lane: None },
    ] {
        assert_eq!(song().apply(&action), Err(MarkerError::NoSuchMarker { id: id(9) }), "{action:?}");
    }
}

#[test]
fn add_region_puts_it_by_start() {
    let added = song()
        .apply(&AddRegion {
            region: Region::new(id(12), 0.0, 8.0, "Intro"),
        })
        .unwrap();
    assert_eq!(region_ids(&added), [12, 10, 11]);
}

#[test]
fn add_region_is_refused_without_length_or_for_a_taken_id() {
    assert_eq!(
        song().apply(&AddRegion {
            region: Region::new(id(12), 8.0, 8.0, "x")
        }),
        Err(MarkerError::EmptyRegion { start: 8.0, end: 8.0 })
    );
    assert_eq!(
        song().apply(&AddRegion {
            region: Region::new(id(12), 9.0, 8.0, "x")
        }),
        Err(MarkerError::EmptyRegion { start: 9.0, end: 8.0 })
    );
    assert_eq!(
        song().apply(&AddRegion {
            region: Region::new(id(1), 0.0, 8.0, "x")
        }),
        Err(MarkerError::MarkExists { id: id(1) })
    );
}

#[test]
fn remove_region() {
    assert_eq!(region_ids(&song().apply(&RemoveRegion { id: id(10) }).unwrap()), [11]);
    assert_eq!(
        song().apply(&RemoveRegion { id: id(1) }),
        Err(MarkerError::NoSuchRegion { id: id(1) })
    );
}

#[test]
fn set_region_bounds_moves_and_reorders() {
    let moved = song()
        .apply(&SetRegionBounds {
            id: id(10),
            start: 40.0,
            end: 56.0,
        })
        .unwrap();
    assert_eq!(region_ids(&moved), [11, 10]);
    assert_eq!(moved.region(id(10)).unwrap().length(), 16.0);
    assert_eq!(
        song().apply(&SetRegionBounds {
            id: id(10),
            start: 30.0,
            end: 20.0
        }),
        Err(MarkerError::EmptyRegion { start: 30.0, end: 20.0 })
    );
    assert_eq!(
        song().apply(&SetRegionBounds {
            id: id(9),
            start: 1.0,
            end: 2.0
        }),
        Err(MarkerError::NoSuchRegion { id: id(9) })
    );
}

#[test]
fn rename_colour_and_lane_a_region() {
    let renamed = song()
        .apply(&RenameRegion {
            id: id(11),
            name: "CH 1".to_string(),
        })
        .unwrap();
    assert_eq!(renamed.region(id(11)).unwrap().name, "CH 1");
    let blue = song()
        .apply(&SetRegionColor {
            id: id(11),
            color: Some(0x0000ff),
        })
        .unwrap();
    assert_eq!(blue.region(id(11)).unwrap().color, Some(0x0000ff));
    let laned = song().apply(&SetRegionLane { id: id(11), lane: Some(2) }).unwrap();
    assert_eq!(laned.region(id(11)).unwrap().lane, Some(2));
    for action in [
        RenameRegion {
            id: id(1),
            name: "x".to_string(),
        },
        SetRegionColor { id: id(1), color: None },
        SetRegionLane { id: id(1), lane: None },
    ] {
        assert_eq!(song().apply(&action), Err(MarkerError::NoSuchRegion { id: id(1) }), "{action:?}");
    }
}

#[test]
fn name_a_ruler_lane_and_unname_it() {
    let named = song()
        .apply(&NameRulerLane {
            lane: 2,
            name: "Sections".to_string(),
        })
        .unwrap();
    assert_eq!(named.lanes(), ["", "", "Sections"]);
    let unnamed = named
        .apply(&NameRulerLane {
            lane: 2,
            name: std::string::String::new(),
        })
        .unwrap();
    assert!(unnamed.lanes().is_empty());
    assert_eq!(
        song().apply(&NameRulerLane {
            lane: 65,
            name: "x".to_string()
        }),
        Err(MarkerError::NoSuchLane { lane: 65 })
    );
}

#[test]
fn from_parts_makes_anything_valid() {
    let tidy = Marks::from_parts(
        [
            Marker::new(id(1), 1.0, "a"),
            Marker::new(id(1), 2.0, "again"),
            Marker::new(id(2), f64::NAN, "x"),
        ],
        [Region::new(id(1), 0.0, 1.0, "taken"), Region::new(id(3), 9.0, 4.0, "backwards")],
        [],
    );
    assert_eq!((marker_ids(&tidy), region_ids(&tidy)), (vec![1], vec![3]));
    assert_eq!((tidy.region(id(3)).unwrap().start, tidy.region(id(3)).unwrap().end), (4.0, 9.0));
}

#[test]
fn a_marker_and_a_region_are_numbered_and_unnumbered() {
    let numbered = song()
        .apply(&SetMarkerNumber {
            id: id(2),
            number: Some(7),
        })
        .unwrap();
    assert_eq!(numbered.marker(id(2)).unwrap().number, Some(7));
    let unnumbered = numbered.apply(&SetMarkerNumber { id: id(2), number: None }).unwrap();
    assert_eq!(unnumbered.marker(id(2)).unwrap().number, None);
    let region = song()
        .apply(&SetRegionNumber {
            id: id(10),
            number: Some(3),
        })
        .unwrap();
    assert_eq!(region.region(id(10)).unwrap().number, Some(3));
    assert_eq!(
        song().apply(&SetMarkerNumber {
            id: id(10),
            number: Some(1)
        }),
        Err(MarkerError::NoSuchMarker { id: id(10) }),
        "10 is a region"
    );
    assert_eq!(
        song().apply(&SetRegionNumber {
            id: id(1),
            number: Some(1)
        }),
        Err(MarkerError::NoSuchRegion { id: id(1) }),
        "1 is a marker"
    );
}

#[test]
fn from_parts_drops_unnamed_lanes_at_the_end_as_naming_one_empty_does() {
    let marks = Marks::from_parts([], [], ["".to_string(), "Sections".to_string(), String::new(), String::new()]);
    assert_eq!(marks.lanes(), ["", "Sections"]);
    let unnamed = marks
        .apply(&NameRulerLane {
            lane: 1,
            name: String::new(),
        })
        .unwrap();
    assert!(unnamed.lanes().is_empty(), "the same rule as the action's");
    assert!(Marks::from_parts([], [], [String::new()]).lanes().is_empty());
}

#[test]
fn json_round_trips() {
    let json = serde_json::to_string(&song()).unwrap();
    let back: Marks = serde_json::from_str(&json).unwrap();
    assert_eq!(back, song());
    let action: MarkerAction = serde_json::from_str(r#"{"action": "move_marker", "id": 3, "at": 12.5}"#).unwrap();
    assert_eq!(action, MoveMarker { id: id(3), at: 12.5 });
}
