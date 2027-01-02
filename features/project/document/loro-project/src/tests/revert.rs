//! One chosen step taken back: under whoever reverts it, with everything
//! done since kept, and undone as any step is.

use automation::{AutomationAction, Envelope, EnvelopeId, Target};
use curve::Point;
use item::{Item, ItemAction, ItemId};
use mixer::MixerAction;
use project::{HistoryAction, ProjectAction, ProjectError, ProjectRefusal, ProjectState, RevertAction, SharedStep, StepId};
use track::{Track, TrackAction, TrackId};

use crate::LoroProject;

const UNDO: ProjectAction = ProjectAction::History(HistoryAction::Undo);
const REDO: ProjectAction = ProjectAction::History(HistoryAction::Redo);

fn track(id: u64, name: &str) -> ProjectAction {
    TrackAction::AddTrack {
        track: Track::new(TrackId(id), name),
    }
    .into()
}

fn name(id: u64, name: &str) -> ProjectAction {
    TrackAction::RenameTrack {
        id: TrackId(id),
        name: name.into(),
    }
    .into()
}

fn level(id: u64, gain: f64) -> ProjectAction {
    MixerAction::SetVolume {
        id: TrackId(id).into(),
        gain,
    }
    .into()
}

fn item(id: u64, track: u64) -> ProjectAction {
    ItemAction::AddItem {
        item: Item::new(ItemId(id), TrackId(track), "audio", id as f64, 1.0),
    }
    .into()
}

/// Two people in one song of `song`.
fn pair(song: &[ProjectAction]) -> [LoroProject; 2] {
    let mut made = LoroProject::new(100);
    made.execute_all(song).unwrap();
    [1, 2].map(|peer| LoroProject::restore(peer, &[made.snapshot()]).unwrap())
}

fn meet(pair: &mut [LoroProject; 2]) -> ProjectState {
    for (from, to) in [(0, 1), (1, 0)] {
        let update = pair[from].missing_from(&pair[to].version());
        pair[to].receive(&[update]).unwrap();
    }
    assert_eq!(pair[0].state(), pair[1].state());
    pair[0].state()
}

fn last(copy: &LoroProject) -> SharedStep {
    copy.steps(0, 1).steps.remove(0)
}

fn revert(copy: &mut LoroProject, step: StepId, keep_later: bool) -> Result<(), ProjectRefusal> {
    let before = (copy.version(), copy.state());
    let action = RevertAction::RevertStep { step, keep_later };
    match copy.execute_all(&[action.into()]) {
        Ok(_) => Ok(()),
        Err(ProjectError::Project(why)) => {
            assert_eq!((copy.version(), copy.state()), before, "refused, and nothing changed");
            Err(why)
        }
        Err(other) => panic!("{other}"),
    }
}

fn gain(state: &ProjectState, id: u64) -> f64 {
    state.mixer.strip(TrackId(id)).gain
}

fn called(state: &ProjectState, id: u64) -> String {
    state.tracks.get(TrackId(id)).unwrap().name.clone()
}

/// Who moved what, and how far, is in the history everybody reads.
#[test]
fn clips_moved_say_how_far_to_everyone() {
    let mut two = pair(&[track(1, "Kick"), item(2, 1), item(3, 1)]);
    let to = |id: u64, position| -> ProjectAction {
        ItemAction::MoveItem {
            id: ItemId(id),
            track: TrackId(1),
            position,
        }
        .into()
    };
    two[0].execute_all(&[to(2, 1.738), to(3, 2.738)]).unwrap();
    meet(&mut two);
    assert_eq!(last(&two[1]).label, "Move 2 items 262 ms earlier");
    assert!(!last(&two[1]).yours);
    two[0].execute_all(&[to(2, 1.75)]).unwrap();
    assert_eq!(last(&two[0]).label, "Move item 12 ms later");
    // Each its own way: no one distance.
    two[0].execute_all(&[to(2, 2.0), to(3, 5.0)]).unwrap();
    assert_eq!(last(&two[0]).label, "Move item");
}

#[test]
fn a_step_is_reverted_under_another_author_and_undo_takes_the_revert_back() {
    let mut two = pair(&[track(1, "One"), track(2, "Two")]);
    two[0].execute_all(&[name(1, "First")]).unwrap();
    let step = last(&two[0]);
    two[0].execute_all(&[level(2, 0.5)]).unwrap();
    meet(&mut two);
    two[1].execute_all(&[level(1, 0.25)]).unwrap();
    revert(&mut two[1], step.step, false).unwrap();
    let state = meet(&mut two);
    assert_eq!((called(&state, 1).as_str(), gain(&state, 1), gain(&state, 2)), ("One", 0.25, 0.5));
    let made = last(&two[0]);
    assert_eq!(
        (made.label.as_str(), made.step.author, made.yours),
        ("Revert: Rename track", 2, false)
    );
    assert!(last(&two[1]).yours);

    // The other's own undo still goes back over what they did, not over this.
    two[0].execute_all(&[UNDO]).unwrap();
    assert_eq!(gain(&meet(&mut two), 2), 1.0);
    two[1].execute_all(&[UNDO]).unwrap();
    assert_eq!(called(&meet(&mut two), 1), "First");
    two[1].execute_all(&[REDO]).unwrap();
    assert_eq!(called(&meet(&mut two), 1), "One");

    // And after both opened the song again.
    let mut again = LoroProject::restore(9, &[two[1].snapshot()]).unwrap();
    again.remember_as(2);
    again.execute_all(&[UNDO]).unwrap();
    assert_eq!(called(&again.state(), 1), "First");
    revert(&mut again, made.step, false).unwrap_err();
}

#[test]
fn what_changed_again_since_stays_and_is_warned_of() {
    let mut two = pair(&[track(1, "One"), track(2, "Two")]);
    two[0].execute_all(&[name(1, "First"), level(1, 0.5), level(2, 0.5)]).unwrap();
    let step = last(&two[0]).step;
    meet(&mut two);
    two[1].execute_all(&[level(1, 0.75)]).unwrap();
    meet(&mut two);
    assert_eq!(revert(&mut two[0], step, false), Err(ProjectRefusal::ChangedSince { by: 2 }));
    revert(&mut two[0], step, true).unwrap();
    let state = meet(&mut two);
    assert_eq!((called(&state, 1).as_str(), gain(&state, 1), gain(&state, 2)), ("One", 0.75, 1.0));
    // Again, there's nothing of it left.
    assert!(revert(&mut two[1], step, true).is_err());
}

#[test]
fn a_step_all_written_over_or_already_undone_or_unknown_is_refused() {
    let mut two = pair(&[track(1, "One")]);
    two[0].execute_all(&[level(1, 0.5)]).unwrap();
    let step = last(&two[0]).step;
    two[0].execute_all(&[level(1, 0.6)]).unwrap();
    assert_eq!(revert(&mut two[0], step, true), Err(ProjectRefusal::Overwritten { by: 1 }));
    let nowhere = StepId { author: 77, first: 3 };
    assert_eq!(
        revert(&mut two[0], nowhere, true),
        Err(ProjectRefusal::NoSuchStep { step: nowhere })
    );
    let action = RevertAction::RevertStep { step, keep_later: true };
    assert_eq!(
        two[0].execute_all(&[action.into(), level(1, 0.1)]),
        Err(ProjectRefusal::RevertAlone.into())
    );
    assert_eq!(gain(&two[0].state(), 1), 0.6);
}

#[test]
fn a_track_somebody_worked_on_since_is_not_taken_out() {
    let on_it: [(&str, ProjectAction); 6] = [
        ("an item", item(1, 2)),
        ("a level", level(2, 0.5)),
        (
            "a track inside it",
            TrackAction::AddTrack {
                track: Track {
                    parent: Some(TrackId(2)),
                    ..Track::new(TrackId(3), "Inside")
                },
            }
            .into(),
        ),
        (
            "a send",
            routing::RoutingAction::AddSend {
                send: routing::Send::new(
                    routing::SendId(1),
                    TrackId(1),
                    routing::Destination::Track {
                        track: TrackId(2),
                        channels: routing::Channels::STEREO,
                    },
                ),
            }
            .into(),
        ),
        (
            "an effect",
            effect_chains::EffectsAction {
                owner: effect_chains::Owner::Track(TrackId(2)),
                action: signal::ChainAction::AddBlock {
                    layer: signal::MAIN.into(),
                    block: signal::Block::new("1", signal::BlockKind::Signal("eq".into())),
                    at: None,
                },
            }
            .into(),
        ),
        (
            "automation",
            AutomationAction::AddEnvelope {
                envelope: Envelope::new(EnvelopeId(1), Target::Volume(TrackId(2))),
            }
            .into(),
        ),
    ];
    for (what, work) in on_it {
        let mut two = pair(&[track(1, "One")]);
        two[0].execute_all(&[track(2, "New")]).unwrap();
        let step = last(&two[0]).step;
        meet(&mut two);
        two[1].execute_all(&[work]).unwrap_or_else(|why| panic!("{what}: {why}"));
        meet(&mut two);
        for keep_later in [false, true] {
            assert_eq!(
                revert(&mut two[0], step, keep_later),
                Err(ProjectRefusal::StepInUse { by: 2 }),
                "{what}"
            );
        }
        // Once that's gone, so may the track.
        two[1].execute_all(&[UNDO]).unwrap();
        meet(&mut two);
        revert(&mut two[0], step, false).unwrap_or_else(|why| panic!("{what}, taken back: {why}"));
        assert!(meet(&mut two).tracks.get(TrackId(2)).is_none(), "{what}");
    }
}

#[test]
fn what_a_step_took_out_comes_back_beside_what_was_added_since() {
    let mut two = pair(&[track(1, "One"), track(2, "Two"), item(1, 2), level(2, 0.3), track(3, "Three")]);
    two[0].execute_all(&[TrackAction::RemoveTrack { id: TrackId(2) }.into()]).unwrap();
    let step = last(&two[0]).step;
    meet(&mut two);
    two[1].execute_all(&[track(9, "Later"), item(8, 9)]).unwrap();
    meet(&mut two);
    revert(&mut two[1], step, false).unwrap();
    let state = meet(&mut two);
    let names: Vec<_> = state.tracks.all().iter().map(|track| track.name.as_str()).collect();
    assert_eq!(names, ["One", "Two", "Three", "Later"]);
    assert_eq!(gain(&state, 2), 0.3);
    assert!(state.items.on(TrackId(2)).next().is_some() && state.items.on(TrackId(9)).next().is_some());
}

#[test]
fn an_item_is_not_brought_back_to_a_track_that_has_gone() {
    let mut two = pair(&[track(1, "One"), track(2, "Two"), item(1, 2)]);
    two[0].execute_all(&[ItemAction::RemoveItem { id: ItemId(1) }.into()]).unwrap();
    let step = last(&two[0]).step;
    two[0].execute_all(&[TrackAction::RemoveTrack { id: TrackId(2) }.into()]).unwrap();
    assert_eq!(
        revert(&mut two[0], step, true),
        Err(ProjectRefusal::NoTrackForItem { track: TrackId(2) })
    );
}

#[test]
fn a_number_taken_again_since_is_left_to_who_has_it() {
    let mut two = pair(&[track(1, "One"), item(1, 1)]);
    two[0].execute_all(&[ItemAction::RemoveItem { id: ItemId(1) }.into()]).unwrap();
    let step = last(&two[0]).step;
    meet(&mut two);
    two[1]
        .execute_all(&[
            item(1, 1),
            ItemAction::MoveItem {
                id: ItemId(1),
                track: TrackId(1),
                position: 30.0,
            }
            .into(),
        ])
        .unwrap();
    meet(&mut two);
    assert_eq!(revert(&mut two[0], step, true), Err(ProjectRefusal::StepInUse { by: 2 }));
}

#[test]
fn a_named_group_is_one_step_and_an_edit_that_arrived_inside_it_stays() {
    let mut two = pair(&[track(1, "One"), track(2, "Two")]);
    two[0].begin_named_group("Tidy the kit");
    two[0].execute_all(&[level(1, 0.5)]).unwrap();
    meet(&mut two);
    two[1].execute_all(&[level(1, 0.7)]).unwrap();
    meet(&mut two);
    two[0].execute_all(&[name(2, "Tidied")]).unwrap();
    two[0].end_group();
    meet(&mut two);
    // In the order they were begun: the other's edit came inside it.
    let steps = two[1].steps(0, 2).steps;
    assert_eq!((steps[0].label.as_str(), steps[1].label.as_str()), ("Track volume", "Tidy the kit"));
    let step = &steps[1];
    assert_eq!(revert(&mut two[1], step.step, false), Err(ProjectRefusal::ChangedSince { by: 2 }));
    revert(&mut two[1], step.step, true).unwrap();
    let state = meet(&mut two);
    assert_eq!((gain(&state, 1), called(&state, 2).as_str()), (0.7, "Two"));
}

#[test]
fn a_ride_written_over_is_heard_again_once_the_later_one_is_reverted() {
    let lane = EnvelopeId(1);
    let ride = |value: f64| -> ProjectAction {
        let points = (0..5).map(|n| Point::new(f64::from(n), value)).collect();
        AutomationAction::WritePoints { id: lane, points }.into()
    };
    let [mut copy, _] = pair(&[
        track(1, "One"),
        AutomationAction::AddEnvelope {
            envelope: Envelope::new(lane, Target::Volume(TrackId(1))),
        }
        .into(),
    ]);
    copy.execute_all(&[ride(0.5)]).unwrap();
    let first = copy.state();
    copy.execute_all(&[ride(0.9)]).unwrap();
    let step = last(&copy).step;
    copy.execute_all(&[name(1, "Later")]).unwrap();
    revert(&mut copy, step, false).unwrap();
    let points = |state: &ProjectState| state.automation.get(lane).unwrap().points.clone();
    assert_eq!(points(&copy.state()), points(&first));
    let reopened = LoroProject::restore(5, &[copy.snapshot()]).unwrap();
    assert_eq!(points(&reopened.state()), points(&first));
    assert_eq!(called(&reopened.state(), 1), "Later");
}

#[test]
fn a_revert_is_itself_reverted_and_steps_are_paged_newest_first() {
    let [mut copy, _] = pair(&[track(1, "One")]);
    copy.execute_all(&[name(1, "A")]).unwrap();
    let step = last(&copy).step;
    copy.execute_all(&[level(1, 0.5)]).unwrap();
    revert(&mut copy, step, false).unwrap();
    let step = last(&copy).step;
    revert(&mut copy, step, false).unwrap();
    assert_eq!(called(&copy.state(), 1), "A");
    let page = copy.steps(1, 2);
    assert_eq!(page.total, 5);
    let labels: Vec<_> = page.steps.iter().map(|step| step.label.as_str()).collect();
    assert_eq!(labels, ["Revert: Rename track", "Track volume"]);
}

/// A song written by the version before steps carried their titles.
#[test]
fn a_step_an_older_version_wrote_is_reverted_too() {
    let [mut copy, _] = pair(&[track(1, "One")]);
    let map = copy
        .doc
        .get_map(crate::TRACKS)
        .get("1")
        .unwrap()
        .into_container()
        .unwrap()
        .into_map()
        .unwrap();
    let start = copy.doc.oplog_vv().get(&copy.author()).copied().unwrap_or_default();
    map.insert("name", "Older").unwrap();
    copy.doc.set_next_commit_message(&format!("step/42/{start}"));
    copy.doc.commit();
    assert_eq!(called(&copy.state(), 1), "Older");
    let row = last(&copy);
    assert_eq!((row.label.as_str(), row.yours), ("Edit song", false));
    revert(&mut copy, row.step, false).unwrap();
    assert_eq!(called(&copy.state(), 1), "One");
}
