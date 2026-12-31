//! A song an app from before parts of their own wrote (`SCHEMA` 1: lanes,
//! comps, groups, stretch markers and the tempo map each one value), kept
//! as a file. Every later app opens it with nothing lost.

use comping::{Area, CompId, CompingAction, Lane, LaneId};
use group::{GroupAction, GroupId, Role};
use item::{ItemAction, StretchMarker};
use project::lanes::{LaneAction, Owner};
use tempo_map::{TempoAction, TempoPoint};

use super::*;

const SONG: &[u8] = include_bytes!("fixtures/schema-1.song");

fn opened(peer: u64) -> LoroProject {
    LoroProject::restore(peer, &[SONG.to_vec()]).expect("a song of ours")
}

fn on_kick(action: CompingAction) -> ProjectAction {
    let owner = Owner::Track(TrackId(1));
    LaneAction { owner, action }.into()
}

/// How many lanes, comp areas, stretch markers, tempo points and members of
/// the group `state` has.
fn parts(state: &ProjectState) -> [usize; 5] {
    let comping = state.compings.get(Owner::Track(TrackId(1))).expect("the kick has lanes");
    [
        comping.lanes().len(),
        comping.comps()[0].areas.len(),
        state.items.get(ItemId(10)).expect("the item").stretch_markers.len(),
        state.tempo.points().len(),
        state.groups.get(GroupId(1)).expect("the group").members.len(),
    ]
}

/// An edit of each thing that was one value and is parts now.
fn edits() -> [ProjectAction; 5] {
    let area = Area::new(8.0, 9.0, LaneId(3));
    let id = ItemId(10);
    let marker = StretchMarker::new(0.3, 0.3);
    let point = TempoPoint::new(12.0, 90.0);
    let member = GroupAction::AddMember {
        id: GroupId(1),
        track: TrackId(2),
        role: Role::Both,
    };
    let lane = Lane::new(LaneId(4), "4");
    [
        on_kick(CompingAction::AddCompArea { comp: CompId(1), area }),
        on_kick(CompingAction::AddLane { lane, at: Some(1) }),
        ItemAction::AddStretchMarker { id, marker }.into(),
        TempoAction::AddTempoPoint { point }.into(),
        member.into(),
    ]
}

#[test]
fn a_song_from_before_parts_opens_whole_and_is_edited_by_parts() {
    let mut song = opened(7);
    assert_eq!((song.written_in(), song.newer()), (1, None));
    let was = song.state();
    assert_eq!(parts(&was), [3, 3, 2, 2, 1]);
    for edit in edits() {
        song.execute_all(&[edit]).unwrap();
    }
    assert_eq!(song.written_in(), SCHEMA);
    assert_eq!(parts(&song.state()), [4, 5, 3, 3, 2]);
    for _ in edits() {
        song.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
    }
    assert_eq!(song.state(), was);
}

/// Two copies of it, edited apart before either had its parts written out.
#[test]
fn two_people_open_the_old_song_and_each_ones_edits_are_kept() {
    let (mut one, mut two) = (opened(7), opened(8));
    let [area, lane, marker, tempo, member] = edits();
    for edit in [area, marker, member] {
        one.execute_all(&[edit]).unwrap();
    }
    for edit in [lane, tempo] {
        two.execute_all(&[edit]).unwrap();
    }
    let (from_one, from_two) = (one.snapshot(), two.snapshot());
    one.receive(&[from_two]).unwrap();
    two.receive(&[from_one]).unwrap();
    assert_eq!(one.state(), two.state());
    assert_eq!(parts(&one.state()), [4, 5, 3, 3, 2]);
}
