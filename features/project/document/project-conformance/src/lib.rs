//! What every [`Project`] promises: it does exactly what the contract's
//! rule says, a refused action or batch changes nothing, and undo takes
//! back one step (one action, or one batch) and redo brings it back. Each
//! implementation runs them with `project_conformance::suite!(<a way to
//! make an empty one>)`.

use automation::{AutomationAction, Envelope, EnvelopeId, Mode, Point, Target};
use fx_chain::{Chain, EffectId, FxAction, Slot, SlotId};
use item::{Fade, Item, ItemAction, ItemError, ItemId};
use marker::{MarkId, Marker, MarkerAction, Region};
use mixer::{MixerAction, StripId};
use project::{HistoryAction, Project, ProjectAction, ProjectError, ProjectRefusal, ProjectState};
use routing::{RoutingAction, Send, SendId};
use tempo_map::{TempoAction, TempoPoint, TimeSignature};
use timebase::{Timebase, TimebaseAction};
use track::{Track, TrackAction, TrackId};

fn song() -> ProjectState {
    let mut kick = Item::new(ItemId(10), TrackId(1), "audio", 1.0, 2.0);
    kick.data.insert("source".into(), item::KindValue::Text("kick.wav".into()));
    ProjectState::from_parts([Track::new(TrackId(1), "Drums"), Track::new(TrackId(2), "Bass")], [kick])
}

/// One of every kind of part's actions, then the items', then removing a
/// track with everything hanging on it.
fn actions() -> Vec<ProjectAction> {
    let mut actions = vec![
        // Items on track 1 keep their beats, so the tempo edits move them.
        TimebaseAction::SetProjectTimebase { timebase: Timebase::Beats }.into(),
        TimebaseAction::SetTrackTimebase {
            track: TrackId(2),
            timebase: Some(Timebase::Time),
        }
        .into(),
        TempoAction::SetTempoAt { at: 0.0, bpm: 96.0 }.into(),
        TempoAction::AddTempoPoint {
            point: TempoPoint {
                signature: Some(TimeSignature::new(6, 8)),
                ..TempoPoint::new(8.0, 120.0)
            },
        }
        .into(),
        MarkerAction::AddMarker {
            marker: Marker::new(MarkId(1), 0.5, "=START"),
        }
        .into(),
        MarkerAction::AddRegion {
            region: Region::new(MarkId(2), 1.0, 5.0, "Verse"),
        }
        .into(),
        MarkerAction::SetRegionBounds {
            id: MarkId(2),
            start: 1.0,
            end: 9.0,
        }
        .into(),
        MarkerAction::NameRulerLane {
            lane: 1,
            name: "Sections".into(),
        }
        .into(),
        RoutingAction::AddSend {
            send: Send::to_track(SendId(1), TrackId(1), TrackId(2)),
        }
        .into(),
        RoutingAction::SetSendLevel { id: SendId(1), gain: 0.5 }.into(),
        RoutingAction::SetParentSend { track: TrackId(1), on: false }.into(),
        MixerAction::SetVolume {
            id: TrackId(2).into(),
            gain: 0.25,
        }
        .into(),
        MixerAction::SetPan {
            id: TrackId(1).into(),
            pan: -0.5,
        }
        .into(),
        MixerAction::SetSolo { id: TrackId(1), soloed: true }.into(),
        MixerAction::SetMute {
            id: StripId::MASTER,
            muted: true,
        }
        .into(),
        FxAction::AddEffect {
            chain: Chain::Track(TrackId(1)),
            slot: Slot::new(SlotId(1), EffectId::new("clap:fts.eq"), "EQ"),
            at: None,
        }
        .into(),
        FxAction::AddEffect {
            chain: Chain::Track(TrackId(1)),
            slot: Slot::new(SlotId(2), EffectId::new("clap:fts.comp"), "Comp"),
            at: Some(0),
        }
        .into(),
        FxAction::MoveEffect {
            id: SlotId(2),
            to: 1,
            chain: None,
        }
        .into(),
        FxAction::SetParameter {
            id: SlotId(1),
            index: 3,
            value: 0.75,
        }
        .into(),
        FxAction::SetEffectEnabled {
            id: SlotId(2),
            enabled: false,
        }
        .into(),
        AutomationAction::AddEnvelope {
            envelope: Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1))),
        }
        .into(),
        AutomationAction::AddEnvelope {
            envelope: Envelope::new(EnvelopeId(2), Target::Parameter { slot: SlotId(1), index: 3 }),
        }
        .into(),
        AutomationAction::AddPoint {
            id: EnvelopeId(1),
            point: Point::new(1.0, 0.5),
        }
        .into(),
        AutomationAction::WritePoints {
            id: EnvelopeId(2),
            points: vec![Point::new(0.0, 0.0), Point::new(2.0, 1.0)],
        }
        .into(),
        AutomationAction::SetEnvelopeMode {
            id: EnvelopeId(1),
            mode: Mode::Latch,
        }
        .into(),
    ];
    actions.extend(item_actions());
    actions.push(TrackAction::RemoveTrack { id: TrackId(1) }.into());
    actions
}

fn item_actions() -> Vec<ProjectAction> {
    vec![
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
        ItemAction::SetFadeShape {
            id: ItemId(11),
            end: item::FadeEnd::Out,
            shape: item::FadeShape::SlowStartEnd,
            curve: 0.5,
        }
        .into(),
        ItemAction::SlipItem { id: ItemId(11), offset: 0.25 }.into(),
        ItemAction::SetItemTimebase {
            id: ItemId(11),
            timebase: Some(Timebase::BeatsPosition),
        }
        .into(),
        ItemAction::AddStretchMarker {
            id: ItemId(11),
            marker: item::StretchMarker::new(0.1, 0.4),
        }
        .into(),
        ItemAction::SetPitch { id: ItemId(11), semitones: 2.0 }.into(),
        ItemAction::SetItemColor {
            id: ItemId(11),
            color: Some(0x123456),
        }
        .into(),
        ItemAction::SetItemLock { id: ItemId(11), locked: true }.into(),
        ItemAction::RemoveItem { id: ItemId(10) }.into(),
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
    let nowhere = Target::Parameter { slot: SlotId(9), index: 0 };
    assert_eq!(
        project.execute(
            AutomationAction::AddEnvelope {
                envelope: Envelope::new(EnvelopeId(9), nowhere.clone()),
            }
            .into()
        ),
        Err(ProjectError::Project(ProjectRefusal::NoSuchTarget { target: nowhere }))
    );
    let batch = vec![
        MixerAction::SetMute {
            id: TrackId(1).into(),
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
