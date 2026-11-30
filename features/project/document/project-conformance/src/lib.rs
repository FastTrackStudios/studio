//! What every [`Project`] promises: it does exactly what the contract's
//! rule says, a refused action or batch changes nothing, and undo takes
//! back one step (one action, or one batch) and redo brings it back. Each
//! implementation runs them with `project_conformance::suite!(<a way to
//! make an empty one>)`.

use item::{Fade, Item, ItemAction, ItemError, ItemId};
use project::{HistoryAction, Project, ProjectAction, ProjectError, ProjectRefusal, ProjectState};
use track::{Track, TrackAction, TrackId};

fn song() -> ProjectState {
    let mut kick = Item::new(ItemId(10), TrackId(1), "audio", 1.0, 2.0);
    kick.data.insert("source".into(), item::KindValue::Text("kick.wav".into()));
    ProjectState::from_parts([Track::new(TrackId(1), "Drums"), Track::new(TrackId(2), "Bass")], [kick])
}

fn actions() -> Vec<ProjectAction> {
    vec![
        TrackAction::SetVolume {
            id: TrackId(2),
            gain: 0.25,
        }
        .into(),
        ItemAction::MoveItem {
            id: ItemId(10),
            track: TrackId(2),
            position: 3.0,
        }
        .into(),
        ItemAction::SetFades {
            id: ItemId(10),
            fade_in: 0.5,
            fade_out: 0.25,
        }
        .into(),
        ItemAction::SplitItem {
            id: ItemId(10),
            at: 4.0,
            new_id: ItemId(11),
        }
        .into(),
        ItemAction::TrimItem {
            id: ItemId(11),
            start: 4.0,
            end: 4.5,
        }
        .into(),
        ItemAction::SetRate { id: ItemId(11), rate: 0.5 }.into(),
        ItemAction::SetItemMute {
            id: ItemId(10),
            muted: true,
        }
        .into(),
        ItemAction::SetItemData {
            id: ItemId(11),
            data: Default::default(),
        }
        .into(),
        ItemAction::RemoveItem { id: ItemId(10) }.into(),
        TrackAction::RemoveTrack { id: TrackId(2) }.into(),
    ]
}

/// A new one is empty; built from a description by its building actions,
/// it holds exactly that project; then every action leaves it as the rule says.
pub fn every_action_does_what_the_rule_says<P: Project>(new: impl Fn() -> P) {
    let project = new();
    assert_eq!(project.state(), ProjectState::default(), "a new one is empty");
    project.execute_all(song().building_actions()).expect("a valid project builds");
    assert_eq!(project.state(), song());
    for action in actions() {
        let expected = project.state().apply(&action).expect("each action in the list is allowed");
        assert_eq!(project.execute(action.clone()), Ok(()), "{action:?}");
        assert_eq!(project.state(), expected, "after {action:?}");
    }
}

/// A refused action, or a batch with one refusal in it, changes nothing.
pub fn a_refusal_changes_nothing<P: Project>(new: impl Fn() -> P) {
    let project = new();
    project.execute_all(song().building_actions()).expect("a valid project builds");
    let refused = project.execute(
        ItemAction::AddItem {
            item: Item::new(ItemId(12), TrackId(9), "audio", 0.0, 1.0),
        }
        .into(),
    );
    assert_eq!(
        refused,
        Err(ProjectError::Project(ProjectRefusal::NoTrackForItem { track: TrackId(9) }))
    );
    let batch = vec![
        TrackAction::SetMute {
            id: TrackId(1),
            muted: true,
        }
        .into(),
        ItemAction::SetFades {
            id: ItemId(10),
            fade_in: 3.0,
            fade_out: 0.0,
        }
        .into(),
    ];
    assert_eq!(
        project.execute_all(batch),
        Err(ProjectError::Item(ItemError::FadesDontFit { id: ItemId(10) }))
    );
    assert_eq!(project.state(), song(), "not even the mute before the refusal");
}

/// Undo takes back one step (a batch is one), redo brings it back, and
/// each says so when there's nothing to take back or bring back.
pub fn undo_takes_back_one_step_and_redo_brings_it_back<P: Project>(new: impl Fn() -> P) {
    let project = new();
    let undo = || project.execute(ProjectAction::History(HistoryAction::Undo));
    let redo = || project.execute(ProjectAction::History(HistoryAction::Redo));
    assert_eq!(undo(), Err(ProjectError::Project(ProjectRefusal::NothingToUndo)));
    project.execute_all(song().building_actions()).expect("a valid project builds");
    project
        .execute(
            ItemAction::SetFades {
                id: ItemId(10),
                fade_in: 0.5,
                fade_out: 0.0,
            }
            .into(),
        )
        .expect("fits");
    let faded = project.state();
    assert_eq!(faded.items.get(ItemId(10)).map(|item| item.fade_in), Some(Fade::linear(0.5)));
    assert_eq!(undo(), Ok(()));
    assert_eq!(project.state(), song(), "the fade is taken back");
    assert_eq!(redo(), Ok(()));
    assert_eq!(project.state(), faded, "and brought back");
    assert_eq!(redo(), Err(ProjectError::Project(ProjectRefusal::NothingToRedo)));
    assert_eq!((undo(), undo()), (Ok(()), Ok(())));
    assert_eq!(project.state(), ProjectState::default(), "the whole build was one step");
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it `Fn() -> impl Project`, empty.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The project's promises (`project-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn every_action_does_what_the_rule_says() {
                $crate::every_action_does_what_the_rule_says($new);
            }

            #[test]
            fn a_refusal_changes_nothing() {
                $crate::a_refusal_changes_nothing($new);
            }

            #[test]
            fn undo_takes_back_one_step_and_redo_brings_it_back() {
                $crate::undo_takes_back_one_step_and_redo_brings_it_back($new);
            }
        }
    };
}
