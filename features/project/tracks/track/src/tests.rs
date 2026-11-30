extern crate std;
use std::{string::ToString, vec, vec::Vec};

use super::{TrackAction::*, *};

fn id(n: u64) -> TrackId {
    TrackId(n)
}

fn track(n: u64) -> Track {
    Track::new(id(n), "t")
}

fn in_folder(n: u64, parent: u64) -> Track {
    Track {
        parent: Some(id(parent)),
        ..track(n)
    }
}

/// Drums (1) is a folder holding kick (2) and snare (3); bass (4) is on its own.
fn band() -> Tracks {
    Tracks::from_tracks([track(1), in_folder(2, 1), in_folder(3, 1), track(4)])
}

fn ids(tracks: &Tracks) -> Vec<u64> {
    tracks.all().iter().map(|track| track.id.0).collect()
}

#[test]
fn add_puts_a_track_at_the_bottom() {
    let added = band().apply(&AddTrack { track: in_folder(5, 1) }).unwrap();
    assert_eq!(ids(&added), [1, 2, 3, 4, 5]);
    assert_eq!(added.get(id(5)).unwrap().parent, Some(id(1)));
}

#[test]
fn add_is_refused_for_a_taken_id_a_missing_folder_or_levels_out_of_range() {
    assert_eq!(
        band().apply(&AddTrack { track: track(2) }),
        Err(TrackError::TrackExists { id: id(2) })
    );
    assert_eq!(
        band().apply(&AddTrack { track: in_folder(5, 9) }),
        Err(TrackError::NoSuchTrack { id: id(9) })
    );
    let loud = Track { gain: 5.0, ..track(5) };
    assert_eq!(
        band().apply(&AddTrack { track: loud }),
        Err(TrackError::GainOutOfRange { gain: 5.0 })
    );
    let wide = Track { pan: 2.0, ..track(5) };
    assert_eq!(band().apply(&AddTrack { track: wide }), Err(TrackError::PanOutOfRange { pan: 2.0 }));
}

#[test]
fn remove_takes_a_track_out() {
    assert_eq!(ids(&band().apply(&RemoveTrack { id: id(3) }).unwrap()), [1, 2, 4]);
}

#[test]
fn remove_is_refused_for_a_missing_track_or_a_full_folder() {
    assert_eq!(band().apply(&RemoveTrack { id: id(9) }), Err(TrackError::NoSuchTrack { id: id(9) }));
    assert_eq!(
        band().apply(&RemoveTrack { id: id(1) }),
        Err(TrackError::FolderNotEmpty { id: id(1) })
    );
}

#[test]
fn rename_changes_the_name_only() {
    let renamed = band()
        .apply(&RenameTrack {
            id: id(4),
            name: "Bass".to_string(),
        })
        .unwrap();
    assert_eq!(renamed.get(id(4)).unwrap().name, "Bass");
    assert_eq!(
        band().apply(&RenameTrack {
            id: id(9),
            name: "x".to_string()
        }),
        Err(TrackError::NoSuchTrack { id: id(9) })
    );
}

#[test]
fn move_puts_a_track_at_a_position_and_in_a_folder() {
    let moved = band()
        .apply(&MoveTrack {
            id: id(4),
            to: 1,
            parent: Some(id(1)),
        })
        .unwrap();
    assert_eq!(ids(&moved), [1, 4, 2, 3]);
    assert_eq!(moved.get(id(4)).unwrap().parent, Some(id(1)));
    let out = band()
        .apply(&MoveTrack {
            id: id(2),
            to: 3,
            parent: None,
        })
        .unwrap();
    assert_eq!((ids(&out), out.get(id(2)).unwrap().parent), (vec![1, 3, 4, 2], None));
}

#[test]
fn move_is_refused_off_the_end_into_itself_or_for_a_missing_track() {
    assert_eq!(
        band().apply(&MoveTrack {
            id: id(4),
            to: 4,
            parent: None
        }),
        Err(TrackError::OutOfRange { to: 4, count: 4 })
    );
    assert_eq!(
        band().apply(&MoveTrack {
            id: id(1),
            to: 0,
            parent: Some(id(2))
        }),
        Err(TrackError::FolderLoop { id: id(1), parent: id(2) })
    );
    assert_eq!(
        band().apply(&MoveTrack {
            id: id(1),
            to: 0,
            parent: Some(id(1))
        }),
        Err(TrackError::FolderLoop { id: id(1), parent: id(1) })
    );
    assert_eq!(
        band().apply(&MoveTrack {
            id: id(9),
            to: 0,
            parent: None
        }),
        Err(TrackError::NoSuchTrack { id: id(9) })
    );
    assert_eq!(
        band().apply(&MoveTrack {
            id: id(4),
            to: 0,
            parent: Some(id(9))
        }),
        Err(TrackError::NoSuchTrack { id: id(9) })
    );
}

#[test]
fn volume_pan_mute_and_solo_set_one_field_each() {
    let set = |action| band().apply(&action).unwrap().get(id(4)).cloned().unwrap();
    assert_eq!(set(SetVolume { id: id(4), gain: 0.5 }).gain, 0.5);
    assert_eq!(set(SetPan { id: id(4), pan: -0.25 }).pan, -0.25);
    assert!(set(SetMute { id: id(4), muted: true }).muted);
    assert!(set(SetSolo { id: id(4), soloed: true }).soloed);
}

#[test]
fn volume_and_pan_are_refused_out_of_range_and_every_setter_for_a_missing_track() {
    for gain in [-0.1, 4.1, f64::NAN] {
        assert!(matches!(
            band().apply(&SetVolume { id: id(4), gain }),
            Err(TrackError::GainOutOfRange { .. })
        ));
    }
    for pan in [-1.1, 1.1, f64::NAN] {
        assert!(matches!(
            band().apply(&SetPan { id: id(4), pan }),
            Err(TrackError::PanOutOfRange { .. })
        ));
    }
    let missing = Err(TrackError::NoSuchTrack { id: id(9) });
    assert_eq!(band().apply(&SetVolume { id: id(9), gain: 1.0 }), missing);
    assert_eq!(band().apply(&SetPan { id: id(9), pan: 0.0 }), missing);
    assert_eq!(band().apply(&SetMute { id: id(9), muted: true }), missing);
    assert_eq!(band().apply(&SetSolo { id: id(9), soloed: true }), missing);
}

#[test]
fn the_mix_follows_volume_pan_mute_and_solo() {
    let tracks = Tracks::from_tracks([
        Track {
            gain: 0.5,
            pan: 0.5,
            ..track(1)
        },
        Track { pan: -1.0, ..track(2) },
        Track { muted: true, ..track(3) },
    ]);
    assert_eq!(
        tracks.mix(id(1)),
        Mix { left: 0.25, right: 0.5 },
        "panned right: the left turned down"
    );
    assert_eq!(tracks.mix(id(2)), Mix { left: 1.0, right: 0.0 });
    assert_eq!(tracks.mix(id(3)), Mix::SILENT);
    assert_eq!(tracks.mix(id(9)), Mix::SILENT, "no such track");
    let soloed = tracks.apply(&SetSolo { id: id(2), soloed: true }).unwrap();
    assert_eq!(soloed.mix(id(1)), Mix::SILENT, "another is soloed");
    assert_eq!(soloed.mix(id(2)), Mix { left: 1.0, right: 0.0 });
}

#[test]
fn a_merged_list_is_made_valid_and_nothing_is_lost() {
    let merged = Tracks::from_tracks([
        in_folder(1, 2),
        in_folder(2, 1), // a loop two people made at once
        in_folder(3, 9), // its folder was removed
        Track {
            gain: 9.0,
            pan: f64::NAN,
            ..track(4)
        },
        track(4),
    ]);
    assert_eq!(ids(&merged), [1, 2, 3, 4], "a repeated id keeps its first");
    assert_eq!(merged.get(id(3)).unwrap().parent, None);
    assert!(
        !merged.is_within(id(1), id(2)) || !merged.is_within(id(2), id(1)),
        "the loop is broken"
    );
    assert_eq!((merged.get(id(4)).unwrap().gain, merged.get(id(4)).unwrap().pan), (MAX_GAIN, 0.0));
}

/// Any folder tree, made by actions in any order, stays a tree: every
/// parent exists, and nothing is inside itself. A small exhaustive property
/// test over every move of every track into every folder.
#[test]
fn folders_stay_a_tree_whatever_moves_are_made() {
    let start = Tracks::from_tracks((1..=5).map(track));
    let mut frontier = vec![start];
    for _ in 0..3 {
        let mut next = Vec::new();
        for tracks in &frontier {
            for moving in 1..=5 {
                for parent in 0..=5 {
                    let parent = (parent > 0).then_some(id(parent));
                    if let Ok(moved) = tracks.apply(&MoveTrack {
                        id: id(moving),
                        to: 0,
                        parent,
                    }) {
                        for track in moved.all() {
                            if let Some(parent) = track.parent {
                                assert!(moved.get(parent).is_some());
                                assert!(!moved.is_within(parent, track.id), "{moved:?}");
                            }
                        }
                        assert_eq!(
                            Tracks::from_tracks(moved.all().iter().cloned()),
                            moved,
                            "a valid list is its own view"
                        );
                        next.push(moved);
                    }
                }
            }
        }
        next.truncate(200);
        frontier = next;
    }
}

#[test]
fn an_action_reads_and_writes_as_json() {
    let action: TrackAction = serde_json::from_str(r#"{"action": "set_volume", "id": 3, "gain": 0.5}"#).unwrap();
    assert_eq!(action, SetVolume { id: id(3), gain: 0.5 });
    let add: TrackAction = serde_json::from_str(r#"{"action": "add_track", "track": {"id": 7, "name": "Keys"}}"#).unwrap();
    assert_eq!(
        add,
        AddTrack {
            track: Track::new(id(7), "Keys")
        },
        "levels default to unity, centred"
    );
    assert!(serde_json::from_str::<TrackAction>(r#"{"action": "explode"}"#).is_err());
}

#[test]
fn the_schema_lists_every_action_with_its_description() {
    let schema = serde_json::to_value(action_schema()).unwrap();
    let names: Vec<_> = schema["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .map(|variant| {
            (
                variant["properties"]["action"]["const"].as_str().unwrap().to_string(),
                variant["description"].is_string(),
            )
        })
        .collect();
    let expected = [
        "add_track",
        "remove_track",
        "rename_track",
        "move_track",
        "set_volume",
        "set_pan",
        "set_mute",
        "set_solo",
    ];
    assert_eq!(names, expected.map(|name| (name.to_string(), true)));
}
