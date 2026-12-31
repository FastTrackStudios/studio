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
fn a_track_is_named_with_the_folders_it_is_in() {
    let named = |n, parent: Option<u64>, name: &str| Track {
        parent: parent.map(id),
        ..Track::new(id(n), name)
    };
    let tracks = Tracks::from_tracks([named(1, None, "Drums"), named(2, Some(1), "Kick"), named(3, Some(2), "In")]);
    assert_eq!(tracks.names(id(3)), ["In", "Kick", "Drums"]);
    assert_eq!(tracks.names(id(1)), ["Drums"]);
    assert!(tracks.names(id(9)).is_empty());
}

#[test]
fn add_puts_a_track_at_the_bottom() {
    let added = band().apply(&AddTrack { track: in_folder(5, 1) }).unwrap();
    assert_eq!(ids(&added), [1, 2, 3, 4, 5]);
    assert_eq!(added.get(id(5)).unwrap().parent, Some(id(1)));
}

#[test]
fn add_is_refused_for_a_taken_id_or_a_missing_folder() {
    assert_eq!(
        band().apply(&AddTrack { track: track(2) }),
        Err(TrackError::TrackExists { id: id(2) })
    );
    assert_eq!(
        band().apply(&AddTrack { track: in_folder(5, 9) }),
        Err(TrackError::NoSuchTrack { id: id(9) })
    );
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
fn a_height_is_set_and_set_back_and_bounded() {
    let tall = band()
        .apply(&SetHeight {
            id: id(4),
            height: Some(24),
        })
        .unwrap();
    assert_eq!(tall.get(id(4)).unwrap().height, Some(24));
    let back = tall.apply(&SetHeight { id: id(4), height: None }).unwrap();
    assert_eq!(back, band(), "none is the look's height again");
    for height in [0, MAX_HEIGHT + 1] {
        assert_eq!(
            band().apply(&SetHeight {
                id: id(4),
                height: Some(height)
            }),
            Err(TrackError::BadHeight { height })
        );
    }
    assert_eq!(
        band().apply(&SetHeight {
            id: id(9),
            height: Some(24)
        }),
        Err(TrackError::NoSuchTrack { id: id(9) })
    );
    // Saved only when set: a song with none reads and writes as before.
    assert!(!serde_json::to_string(&track(1)).unwrap().contains("height"));
    assert_eq!(
        serde_json::from_str::<Track>(&serde_json::to_string(&tall.get(id(4)).unwrap()).unwrap())
            .unwrap()
            .height,
        Some(24)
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
fn a_merged_list_is_made_valid_and_nothing_is_lost() {
    let merged = Tracks::from_tracks([
        in_folder(1, 2),
        in_folder(2, 1), // a loop two people made at once
        in_folder(3, 9), // its folder was removed
        track(4),
        Track::new(id(4), "again"),
    ]);
    assert_eq!(ids(&merged), [1, 2, 3, 4], "a repeated id keeps its first");
    assert_eq!(merged.get(id(3)).unwrap().parent, None);
    assert!(
        !merged.is_within(id(1), id(2)) || !merged.is_within(id(2), id(1)),
        "the loop is broken"
    );
    assert_eq!(merged.get(id(4)).unwrap().name, "t");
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
    let action: TrackAction = serde_json::from_str(r#"{"action": "rename_track", "id": 3, "name": "Bass"}"#).unwrap();
    assert_eq!(
        action,
        RenameTrack {
            id: id(3),
            name: "Bass".to_string()
        }
    );
    let add: TrackAction = serde_json::from_str(r#"{"action": "add_track", "track": {"id": 7, "name": "Keys"}}"#).unwrap();
    assert_eq!(
        add,
        AddTrack {
            track: Track::new(id(7), "Keys")
        },
        "in no folder unless it names one"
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
        "set_track_edit_lock",
        "set_track_type",
        "rename_track",
        "set_height",
        "move_track",
    ];
    assert_eq!(names, expected.map(|name| (name.to_string(), true)));
}

#[test]
fn a_taken_name_is_numbered_past_every_one_taken() {
    let taken = |name: &str| ["Kick", "Kick 2", "Snare"].contains(&name);
    assert_eq!(free_name("Bass", taken), "Bass");
    assert_eq!(free_name("Snare", taken), "Snare 2");
    assert_eq!(free_name("Kick", taken), "Kick 3");
}

#[test]
fn a_track_kind_is_kept_as_its_word_and_an_older_song_has_none() {
    let set = |kind| SetTrackType { id: id(1), kind };
    for kind in TrackKind::ALL {
        let tracks = band().apply(&set(Some(kind))).unwrap();
        let track = tracks.get(id(1)).unwrap();
        assert_eq!(track.kind, Some(kind));
        assert_eq!(TrackKind::from_word(kind.word()), Some(kind));
        assert_eq!(serde_json::to_value(track).unwrap()["kind"], kind.word(), "one word everywhere");
        assert_eq!(tracks.apply(&set(None)).unwrap(), band(), "left to what it holds again");
    }
    let old: Track = serde_json::from_str(r#"{"id": 7, "name": "Keys"}"#).unwrap();
    assert_eq!(old.kind, None);
}
