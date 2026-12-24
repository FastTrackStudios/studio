extern crate std;
use std::{string::ToString, vec, vec::Vec};

use super::{SongKeyAction::*, *};

/// E♭ major from 0, C minor from 60.
fn song() -> SongKey {
    SongKey::from_changes([
        KeyChange {
            at: 60.0,
            key: Key::minor(0),
        },
        KeyChange {
            at: 0.0,
            key: Key::major(3),
        },
    ])
}

#[test]
fn changes_are_in_time_order_and_the_first_is_the_songs_key() {
    let song = song();
    assert_eq!(song.changes().iter().map(|c| c.at).collect::<Vec<_>>(), [0.0, 60.0]);
    assert_eq!(song.key(), Some(Key::major(3)));
    assert_eq!(song.key_at(70.0), Some(Key::minor(0)));
    assert_eq!(song.key_at(-1.0), Some(Key::major(3)), "before the first, the first's");
}

#[test]
fn a_merged_list_drops_what_isnt_a_key_change() {
    let song = SongKey::from_changes([
        KeyChange {
            at: f64::NAN,
            key: Key::major(0),
        },
        KeyChange {
            at: 1.0,
            key: Key::major(12),
        },
        KeyChange {
            at: 2.0,
            key: Key::major(2),
        },
        KeyChange {
            at: 2.0,
            key: Key::major(4),
        },
    ]);
    assert_eq!(
        song.changes(),
        [KeyChange {
            at: 2.0,
            key: Key::major(2)
        }]
    );
}

#[test]
fn the_interval_is_the_nearer_way() {
    assert_eq!(interval(0, 7), -5, "C to G goes down a fourth");
    assert_eq!(interval(0, 5), 5);
    assert_eq!(interval(0, 6), 6, "a tritone goes up");
    assert_eq!(interval(3, 2), -1);
    assert_eq!(interval(4, 4), 0);
}

#[test]
fn roots_parse_and_spell() {
    assert_eq!(Key::parse_root("Eb"), Some((3, false)));
    assert_eq!(Key::parse_root("f#"), Some((6, true)));
    assert_eq!(Key::parse_root("Cb"), Some((11, false)));
    assert_eq!(Key::parse_root("H"), None);
    assert_eq!(
        Key {
            root: 6,
            minor: false,
            sharps: true
        }
        .root_name(),
        "F#"
    );
    assert_eq!(Key::major(6).root_name(), "Gb");
}

#[test]
fn set_key_change_adds_or_replaces() {
    let added = song()
        .apply(&SetKeyChange {
            change: KeyChange {
                at: 30.0,
                key: Key::major(5),
            },
        })
        .unwrap();
    assert_eq!(added.changes().len(), 3);
    let replaced = song()
        .apply(&SetKeyChange {
            change: KeyChange {
                at: 60.0,
                key: Key::major(5),
            },
        })
        .unwrap();
    assert_eq!(replaced.key_at(60.0), Some(Key::major(5)));
    assert_eq!(replaced.changes().len(), 2);
}

#[test]
fn set_key_change_is_refused_off_the_ruler_or_past_b() {
    assert!(matches!(
        song().apply(&SetKeyChange {
            change: KeyChange {
                at: f64::INFINITY,
                key: Key::major(0)
            }
        }),
        Err(SongKeyError::NotATime { .. })
    ));
    assert_eq!(
        song().apply(&SetKeyChange {
            change: KeyChange {
                at: 1.0,
                key: Key::major(12)
            }
        }),
        Err(SongKeyError::NoSuchRoot { root: 12 })
    );
}

#[test]
fn remove_key_change() {
    assert_eq!(song().apply(&RemoveKeyChange { at: 60.0 }).unwrap().changes().len(), 1);
    assert_eq!(
        song().apply(&RemoveKeyChange { at: 5.0 }),
        Err(SongKeyError::NoKeyChangeAt { at: 5.0 })
    );
}

#[test]
fn change_song_key_moves_every_change_and_keeps_each_mode() {
    // E♭ to D: down one, so the C minor bridge becomes B minor.
    let moved = song().apply(&ChangeSongKey { root: 2, sharps: true }).unwrap();
    let keys: Vec<Key> = moved.changes().iter().map(|c| c.key).collect();
    assert_eq!(
        keys,
        [
            Key {
                root: 2,
                minor: false,
                sharps: true
            },
            Key {
                root: 11,
                minor: true,
                sharps: true
            }
        ]
    );
}

#[test]
fn change_song_key_is_refused_without_a_key_or_past_b() {
    assert_eq!(
        SongKey::default().apply(&ChangeSongKey { root: 2, sharps: false }),
        Err(SongKeyError::NoKey)
    );
    assert_eq!(
        song().apply(&ChangeSongKey { root: 13, sharps: false }),
        Err(SongKeyError::NoSuchRoot { root: 13 })
    );
}

fn track(id: u32, name: &str, parent: Option<u32>, is_folder: bool) -> PlanTrack<u32> {
    PlanTrack {
        id,
        name: name.to_string(),
        parent,
        is_folder,
    }
}

#[test]
fn the_plan_leaves_percussion_click_guide_and_markup_alone() {
    let tracks = vec![
        track(1, "Drums", None, true),
        track(2, "Tight Low", Some(1), false),
        track(3, "Bass DI", None, false),
        track(4, "Shaker", None, false),
        track(5, "KEY", None, false),
        track(6, "Click", None, false),
        track(7, "Keys L", None, false),
    ];
    let plan = plan(&tracks);
    assert_eq!(plan.pitched, [3, 7]);
    assert_eq!(plan.left_alone, [2, 4, 5, 6]);
}

#[test]
fn a_parent_loop_doesnt_hang_the_plan() {
    let tracks = vec![track(1, "A", Some(2), false), track(2, "B", Some(1), false)];
    assert_eq!(plan(&tracks).pitched, [1, 2]);
}

#[test]
fn actions_read_as_json_and_errors_say_why() {
    let action: SongKeyAction = serde_json::from_str(r#"{"action": "change_song_key", "root": 3}"#).unwrap();
    assert_eq!(action, ChangeSongKey { root: 3, sharps: false });
    assert!(SongKeyError::NoKey.to_string().contains("no key"));
    assert!(action_schema().as_object().is_some());
}

#[test]
fn root_names_are_the_spelling_rules_plain_names() {
    for root in 0..12u8 {
        for sharps in [false, true] {
            let key = Key {
                root,
                minor: false,
                sharps,
            };
            assert_eq!(key.root_name(), spelling::Spelling::plain(root, sharps).to_string());
            assert_eq!(key.tonic().pitch_class(), root);
        }
    }
    assert_eq!(
        Key {
            root: 3,
            minor: true,
            sharps: false
        }
        .signature()
        .sharps(),
        -6,
        "Ebm: six flats"
    );
}
