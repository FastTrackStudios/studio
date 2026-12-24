//! Hearing another lane to compare (an edit and what it was cut from): no
//! undo step, redo kept, and the edits either side undone as they were made.

use comping::{Choice, CompingAction, Lane, LaneId};
use item::{Item, ItemAction, ItemId};
use project::lanes::{LaneAction, Owner};
use project::{HistoryAction, Project as _, ProjectAction, ProjectError, ProjectRefusal, ProjectState};
use track::{Track, TrackId};

use crate::ProjectDocument;

const RECORDED: LaneId = LaneId(1);
const EDITED: LaneId = LaneId(2);
const KIT: [Owner; 2] = [Owner::Track(TrackId(1)), Owner::Track(TrackId(2))];

/// `action` on every mic of the kit.
fn kit(action: CompingAction) -> Vec<ProjectAction> {
    KIT.iter()
        .map(|owner| {
            LaneAction {
                owner: *owner,
                action: action.clone(),
            }
            .into()
        })
        .collect()
}

fn hear(lane: Option<LaneId>) -> Vec<ProjectAction> {
    kit(CompingAction::AuditionLane { lane })
}

/// Two mics playing their recording, with a lane for the edit.
fn recorded() -> ProjectDocument {
    let document = ProjectDocument::new(1);
    let tracks = [Track::new(TrackId(1), "Kick"), Track::new(TrackId(2), "Snare")];
    let song = ProjectState::from_parts(tracks, [Item::new(ItemId(10), TrackId(1), "audio", 1.0, 2.0)]);
    let mut build = song.building_actions();
    build.extend(kit(CompingAction::AddLane {
        lane: Lane::new(RECORDED, "Take"),
        at: None,
    }));
    build.extend(kit(CompingAction::AddLane {
        lane: Lane::new(EDITED, "Edit"),
        at: None,
    }));
    build.extend(kit(CompingAction::PlayLane { lane: RECORDED }));
    document.execute_all(&build).unwrap();
    document
}

/// The edit: something moved, and its lane chosen.
fn edit(document: &ProjectDocument) {
    let mut actions = kit(CompingAction::PlayLane { lane: EDITED });
    actions.push(
        ItemAction::MoveItem {
            id: ItemId(10),
            track: TrackId(1),
            position: 1.5,
        }
        .into(),
    );
    document.execute_all(&actions).unwrap();
}

fn history(document: &ProjectDocument, action: HistoryAction) -> Result<(), ProjectError> {
    document.execute_all(&[ProjectAction::History(action)]).map(drop)
}

/// What each mic plays.
fn heard(document: &ProjectDocument) -> [Option<Choice>; 2] {
    let project = document.state();
    KIT.map(|owner| project.comping(owner).active())
}

#[test]
fn comparing_leaves_the_song_as_it_was_and_keeps_redo() {
    let document = recorded();
    edit(&document);
    let edited = document.state();
    document
        .execute_all(&kit(CompingAction::RenameLane {
            id: EDITED,
            name: "Tight".into(),
        }))
        .unwrap();
    let renamed = document.state();
    history(&document, HistoryAction::Undo).unwrap();

    document.execute_all(&hear(Some(RECORDED))).unwrap();
    assert_eq!(heard(&document), [Some(Choice::Lane(RECORDED)); 2]);
    document.execute_all(&hear(None)).unwrap();
    assert_eq!(document.state(), edited, "there and back changes nothing");

    history(&document, HistoryAction::Redo).unwrap();
    assert_eq!(document.state(), renamed, "what was undone before comparing is done again");
    assert_eq!(
        history(&document, HistoryAction::Redo),
        Err(ProjectError::Project(ProjectRefusal::NothingToRedo))
    );
}

#[test]
fn undo_takes_back_the_edit_before_the_switch_whichever_side_plays() {
    for switches in [
        vec![Some(RECORDED)],
        vec![Some(RECORDED), None],
        vec![Some(RECORDED), None, Some(RECORDED)],
    ] {
        let document = recorded();
        let before = document.state();
        edit(&document);
        for lane in &switches {
            document.execute_all(&hear(*lane)).unwrap();
        }
        history(&document, HistoryAction::Undo).unwrap();
        assert_eq!(document.state(), before, "the edit and its choice of lane, after {switches:?}");
        history(&document, HistoryAction::Redo).unwrap();
        let project = document.state();
        assert_eq!(project.items.get(ItemId(10)).unwrap().position, 1.5);
        assert_eq!(project.comping(KIT[0]).choice(), Some(Choice::Lane(EDITED)));
    }
}

#[test]
fn everyone_hears_the_switch_and_nobody_can_undo_it() {
    let (cody, carter) = (recorded(), ProjectDocument::new(2));
    edit(&cody);
    carter.import_all(&[cody.missing_from(&carter.version())]);
    let change = cody.execute_all(&hear(Some(RECORDED))).unwrap();
    carter.import_all(&[change]);
    assert_eq!(heard(&carter), [Some(Choice::Lane(RECORDED)); 2]);

    let change = carter.execute_all(&hear(None)).unwrap();
    cody.import_all(&[change]);
    assert_eq!(heard(&cody), [Some(Choice::Lane(EDITED)); 2]);
    assert_eq!(
        history(&carter, HistoryAction::Undo),
        Err(ProjectError::Project(ProjectRefusal::NothingToUndo))
    );
}

/// A script that listens between its edits is still one undo.
#[test]
fn a_switch_inside_a_group_leaves_the_group_one_step() {
    let document = recorded();
    let before = document.state();
    document.begin_group();
    edit(&document);
    document.execute_all(&hear(Some(RECORDED))).unwrap();
    document
        .execute_all(&kit(CompingAction::RenameLane {
            id: EDITED,
            name: "Tight".into(),
        }))
        .unwrap();
    document.end_group();
    history(&document, HistoryAction::Undo).unwrap();
    assert_eq!(document.state(), before);
}
