//! A pass on mics recorded together, after the song is saved and opened
//! again and its lanes are renamed: promoted and rated on each of them.

use comping::{CompingAction, Lane, LaneId};
use editing::{EditGroup, EditGroupId, EditingAction, GroupTrack, Preset};
use item::{Item, ItemAction, ItemId, Rating};
use project::{
    Project as _, ProjectAction, ProjectState,
    lanes::{LaneAction, Owner},
};
use timeline::Timeline;
use timeline_view_model::{Edit, editing_ui, rating_of, takes};
use track::{Track, TrackAction, TrackId};

use super::common::engine;

const NEAR: TrackId = TrackId(1);
const FAR: TrackId = TrackId(2);

fn on(track: TrackId, action: CompingAction) -> ProjectAction {
    let owner = Owner::Track(track);
    LaneAction { owner, action }.into()
}

fn take(id: u64, track: TrackId, lane: u64, start: f64, pass: u64) -> ProjectAction {
    let mut item = Item::new(ItemId(id), track, audio_item::KIND, start, 4.0);
    item.lane = Some(LaneId(lane));
    recording::PassId(ItemId(pass)).stamp(&mut item);
    ItemAction::AddItem { item }.into()
}

/// Two passes on the near mic's second lane, a loop's later one put on a lane
/// used before. The far mic has them on a lane each, the other way round.
fn recorded() -> Vec<ProjectAction> {
    let mut actions = Vec::new();
    for (track, name) in [(NEAR, "Near"), (FAR, "Far")] {
        let track_added = Track::new(track, name);
        actions.push(TrackAction::AddTrack { track: track_added }.into());
        for lane in [1, 2] {
            let id = LaneId(track.0 * 10 + lane);
            let lane = Lane::new(id, lane.to_string());
            actions.push(on(track, CompingAction::AddLane { lane, at: None }));
        }
        let lane = LaneId(track.0 * 10 + 1);
        actions.push(on(track, CompingAction::PlayLane { lane }));
    }
    let mut group = EditGroup::new(EditGroupId(1), "Room", Preset::plain());
    group.tracks = [NEAR, FAR].map(|mic| GroupTrack::new(mic, [])).into();
    actions.push(EditingAction::AddEditGroup { group }.into());
    actions.extend([
        take(101, NEAR, 12, 0.0, 101),
        take(102, NEAR, 12, 4.0, 102),
        take(201, FAR, 22, 0.0, 101),
        take(202, FAR, 21, 4.0, 102),
    ]);
    actions
}

fn done(edit: Option<Edit>) -> Vec<ProjectAction> {
    match edit.expect("something to do") {
        Edit::Together(actions) => actions,
        other => panic!("{other:?}"),
    }
}

/// `(start, end, lane)` of what `track` is comped from.
fn comped(song: &ProjectState, track: TrackId) -> Vec<(f64, f64, u64)> {
    let comping = song.comping(Owner::Track(track));
    let areas = comping.active_comp().map(|comp| comp.areas.clone()).unwrap_or_default();
    areas
        .iter()
        .map(|area| (area.start.round(), area.end.round(), area.lane.0))
        .collect()
}

#[test]
fn a_pass_is_promoted_and_rated_after_a_save_a_reopen_and_a_rename() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let first = engine();
    first.new_session(&folder).unwrap();
    first.project.execute_all(recorded()).unwrap();
    first.save().unwrap();
    drop(first);

    let playing = engine();
    playing.open(&folder).unwrap();
    let name = "Keeper".into();
    playing
        .project
        .execute(on(FAR, CompingAction::RenameLane { id: LaneId(22), name }))
        .unwrap();

    let song = playing.project.state();
    playing
        .project
        .execute_all(done(takes::rate(&song, &Timeline::default(), NEAR, LaneId(12), 4)))
        .unwrap();
    let rated = playing.project.state();
    for id in [101, 102, 201, 202] {
        assert_eq!(rating_of(rated.items.get(ItemId(id)).unwrap()), Some(Rating::Up(4)), "{id}");
    }

    playing
        .project
        .execute_all(done(editing_ui::promote(&rated, NEAR, LaneId(12), None)))
        .unwrap();
    playing.save().unwrap();
    drop(playing);
    let again = engine();
    again.open(&folder).unwrap();
    let song = again.project.state();
    assert_eq!(comped(&song, NEAR), [(0.0, 8.0, 12)]);
    assert_eq!(
        comped(&song, FAR),
        [(0.0, 4.0, 22), (4.0, 8.0, 21)],
        "each pass from the lane it's on there"
    );
}
