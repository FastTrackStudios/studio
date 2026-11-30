extern crate std;
use std::string::ToString;

use item::{Fade, ItemId};
use track::TrackAction;

use super::*;

fn track(id: u64) -> Track {
    Track::new(TrackId(id), "t")
}

fn item(id: u64, on: u64) -> Item {
    Item::new(ItemId(id), TrackId(on), "audio", 1.0, 2.0)
}

fn song() -> ProjectState {
    ProjectState::from_parts([track(1), track(2)], [item(10, 1), item(11, 2)])
}

#[test]
fn a_track_action_changes_the_tracks_by_their_rule() {
    let renamed = song()
        .apply(
            &TrackAction::RenameTrack {
                id: TrackId(2),
                name: "Bass".to_string(),
            }
            .into(),
        )
        .unwrap();
    assert_eq!(renamed.tracks.get(TrackId(2)).unwrap().name, "Bass");
    assert_eq!(renamed.items, song().items);
    assert_eq!(
        song().apply(&TrackAction::RemoveTrack { id: TrackId(9) }.into()),
        Err(ProjectError::Track(TrackError::NoSuchTrack { id: TrackId(9) }))
    );
}

#[test]
fn removing_a_track_removes_its_items() {
    let removed = song().apply(&TrackAction::RemoveTrack { id: TrackId(1) }.into()).unwrap();
    assert_eq!(removed.items.all(), [item(11, 2)]);
}

#[test]
fn an_item_action_changes_the_items_by_their_rule() {
    let moved = song()
        .apply(
            &ItemAction::MoveItem {
                id: ItemId(10),
                track: TrackId(2),
                position: 5.0,
            }
            .into(),
        )
        .unwrap();
    assert_eq!(moved.items.on(TrackId(2)).count(), 2);
    assert_eq!(
        song().apply(&ItemAction::RemoveItem { id: ItemId(99) }.into()),
        Err(ProjectError::Item(ItemError::NoSuchItem { id: ItemId(99) }))
    );
}

#[test]
fn an_item_is_refused_onto_a_track_that_isnt_there() {
    let refused = Err(ProjectError::Project(ProjectRefusal::NoTrackForItem { track: TrackId(9) }));
    assert_eq!(song().apply(&ItemAction::AddItem { item: item(12, 9) }.into()), refused);
    assert_eq!(
        song().apply(
            &ItemAction::MoveItem {
                id: ItemId(10),
                track: TrackId(9),
                position: 0.0
            }
            .into()
        ),
        refused
    );
}

#[test]
fn undo_and_redo_change_nothing_by_the_rule() {
    assert_eq!(song().apply(&ProjectAction::History(HistoryAction::Undo)), Ok(song()));
    assert_eq!(ProjectAction::History(HistoryAction::Redo).undo(), Undo::History);
    assert_eq!(
        ProjectAction::from(TrackAction::SetMute {
            id: TrackId(1),
            muted: true
        })
        .undo(),
        Undo::Step("Mute track")
    );
}

#[test]
fn a_batch_is_all_or_the_first_refusal() {
    let batch = [
        ProjectAction::from(TrackAction::SetMute {
            id: TrackId(1),
            muted: true,
        }),
        ItemAction::RemoveItem { id: ItemId(99) }.into(),
        ItemAction::RemoveItem { id: ItemId(98) }.into(),
    ];
    assert_eq!(
        song().apply_all(&batch),
        Err(ProjectError::Item(ItemError::NoSuchItem { id: ItemId(99) }))
    );
    assert!(song().apply_all(&batch[..1]).unwrap().tracks.get(TrackId(1)).unwrap().muted);
}

#[test]
fn the_building_actions_build_the_project_again() {
    let mut folder = track(3);
    folder.parent = Some(TrackId(1));
    let mut faded = item(12, 3);
    faded.fade_in = Fade::linear(0.5);
    let project = ProjectState::from_parts([track(1), folder, track(2)], [item(10, 1), item(11, 2), faded]);
    let built = ProjectState::default().apply_all(&project.building_actions()).unwrap();
    assert_eq!(built, project);
    assert_eq!(
        project.apply_all(&project.clearing_actions()),
        Ok(ProjectState::default()),
        "and clear it"
    );
}

#[test]
fn the_description_reads_as_json_and_back() {
    let json = r#"{"tracks": [{"id": 1, "name": "Drums"}, {"id": 2, "name": "Kick", "parent": 1, "gain": 0.5}],
                   "items": [{"id": 7, "track": 2, "kind": "audio", "position": 0, "length": 1, "data": {"source": "kick.wav"}}]}"#;
    let project: ProjectState = serde_json::from_str(json).unwrap();
    assert_eq!(project.tracks.len(), 2);
    assert_eq!(project.tracks.get(TrackId(2)).unwrap().parent, Some(TrackId(1)));
    assert_eq!(project.items.all().len(), 1);
    let again: ProjectState = serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
    assert_eq!(again, project);
}

#[test]
fn every_action_reads_as_json_and_the_schema_lists_them_all() {
    let parse = |json: &str| serde_json::from_str::<ProjectAction>(json).unwrap();
    assert_eq!(parse(r#"{"action": "undo"}"#), ProjectAction::History(HistoryAction::Undo));
    assert!(matches!(
        parse(r#"{"action": "set_solo", "id": 1, "soloed": true}"#),
        ProjectAction::Track(_)
    ));
    assert!(matches!(
        parse(r#"{"action": "set_fades", "id": 1, "fade_in": 0, "fade_out": 1}"#),
        ProjectAction::Item(_)
    ));
    let schema = serde_json::to_string(&action_schema()).unwrap();
    for name in ["add_track", "set_solo", "split_item", "set_item_data", "undo", "redo"] {
        assert!(schema.contains(&std::format!("\"{name}\"")), "{name} is listed");
    }
    let refusal = serde_json::to_value(ProjectError::Project(ProjectRefusal::NothingToUndo)).unwrap();
    assert_eq!(refusal["error"], "nothing_to_undo");
}

/// The old engine's whole-song render ran from 0 to where the last item
/// ends, muted ones included, rounded to the nearest frame
/// (`engine-listen/src/mix_measure.rs:954` and `:326` at `6985ad98f`).
#[test]
fn the_song_ends_where_its_last_item_does_muted_or_not() {
    assert_eq!((ProjectState::default().end(), ProjectState::default().song_frames(48_000)), (0.0, 0));
    let mut late = Item::new(ItemId(12), TrackId(1), "audio", 15.0, 1.0);
    late.muted = true;
    let project = ProjectState::from_parts([track(1)], [item(10, 1), late]);
    assert_eq!(project.end(), 16.0);
    assert_eq!(project.song_frames(48_000), 768_000);
    let odd = ProjectState::from_parts([track(1)], [Item::new(ItemId(1), TrackId(1), "audio", 0.0, 1.000_01)]);
    assert_eq!(odd.song_frames(48_000), 48_000, "0.48 of a frame rounds down");
    let odd = ProjectState::from_parts([track(1)], [Item::new(ItemId(1), TrackId(1), "audio", 0.0, 1.000_011)]);
    assert_eq!(odd.song_frames(48_000), 48_001, "0.528 of a frame rounds up");
}
