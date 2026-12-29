//! An edit that is listened for takes seconds, and the song goes on being
//! edited meanwhile.

use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicUsize, Ordering},
};

use actions::{Action, Refusal};
use item::{Item, ItemAction, ItemId};
use project::{Project as _, ProjectState};
use track::{Track, TrackId};

use super::common::{Room, engine};
use crate::studio::{Apart, Recording};

/// Works out every edit as the item 1 s later than it was asked about, and
/// each time does the next of `meanwhile` to the song before it answers.
#[derive(Default)]
struct Slow {
    meanwhile: Mutex<Vec<Action>>,
    copy: OnceLock<Apart>,
    asked: AtomicUsize,
}

impl Recording for Slow {
    fn work_out(&self, song: ProjectState, _: &Action, _: &studio_engine::Stop) -> Result<studio_engine::WorkedOut, Refusal> {
        self.asked.fetch_add(1, Ordering::Relaxed);
        let next = {
            let mut waiting = self.meanwhile.lock().unwrap();
            (!waiting.is_empty()).then(|| waiting.remove(0))
        };
        if let Some(next) = next {
            self.copy.get().unwrap().run(next).answer?;
        }
        let position = song.items.get(ItemId(1)).unwrap().position + 1.0;
        Ok(studio_engine::WorkedOut {
            answer: serde_json::Value::Null,
            actions: vec![to(position).into()],
        })
    }
    fn read_edit(&self, _: ProjectState, _: &Action) -> Result<serde_json::Value, Refusal> {
        unreachable!("nothing is read here")
    }
    fn start(&self, _: recording::RecordMode, _: session::Author, _: bool) -> Result<f64, recording::RecordingError> {
        unreachable!("nothing records here")
    }
    fn over(&self, _: session::Author) -> bool {
        false
    }
    fn finish(
        &self,
        _: (project::ProjectState, Option<u64>),
        _: session::Author,
        _: &mut dyn FnMut(Vec<project::ProjectAction>) -> Option<sync::Version>,
    ) -> Result<serde_json::Value, recording::RecordingError> {
        unreachable!("nothing records here")
    }
    fn recording(&self) -> bool {
        false
    }
    fn serve(&self, _: actions::Request) -> Result<Option<serde_json::Value>, Refusal> {
        Ok(None)
    }
    fn input_names(&self) -> Vec<String> {
        Vec::new()
    }
    fn input_devices(&self) -> Vec<(String, bool)> {
        Vec::new()
    }
    fn midi_ports(&self, _: bool) -> Option<mixer::ListedPorts> {
        None
    }
}

fn to(position: f64) -> ItemAction {
    ItemAction::MoveItem {
        id: ItemId(1),
        track: TrackId(1),
        position,
    }
}

/// An edit run while `meanwhile` is done to the song: its answer, where the
/// item is after, and how often it was worked out.
fn edited(meanwhile: Vec<Action>) -> (Result<Option<serde_json::Value>, Refusal>, f64, usize) {
    let engine = engine();
    let song = ProjectState::from_parts(
        [Track::new(TrackId(1), "Kick")],
        [Item::new(ItemId(1), TrackId(1), "audio", 1.0, 1.0)],
    );
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let slow = Arc::new(Slow {
        meanwhile: Mutex::new(meanwhile),
        ..Slow::default()
    });
    assert!(slow.copy.set(cody.borrow().apart_on(slow.clone())).is_ok());
    let request = item_editing::ArrangeRequest::ReverseItems {
        on: item_editing::On::items(vec![ItemId(1)]),
    };
    let ran = cody.borrow().apart_on(slow.clone()).run(Action::Arrange(request));
    let position = cody.borrow().project().items.get(ItemId(1)).unwrap().position;
    (ran.answer, position, slow.asked.load(Ordering::Relaxed))
}

#[test]
fn an_edit_is_made_of_the_song_as_it_is_when_it_is_done() {
    let (answer, position, asked) = edited(vec![to(5.0).into()]);
    assert!(answer.is_ok(), "{answer:?}");
    // The hand's move is kept, and the edit is made on top of it.
    assert_eq!((position, asked), (6.0, 2));
}

#[test]
fn what_an_edit_isn_t_made_of_may_change_meanwhile() {
    let fader = mixer::MixerAction::SetVolume {
        id: mixer::StripId::Track(TrackId(1)),
        gain: 0.5,
    };
    let (answer, position, asked) = edited(vec![fader.into()]);
    assert!(answer.is_ok(), "{answer:?}");
    assert_eq!((position, asked), (2.0, 1));
}

#[test]
fn an_edit_of_a_song_that_never_stands_still_is_refused_and_changes_nothing() {
    let (answer, position, asked) = edited([3.0, 4.0, 5.0].map(|at| to(at).into()).to_vec());
    assert!(answer.is_err());
    assert_eq!((position, asked), (5.0, 3));
}

#[test]
fn edits_asked_for_together_are_one_step_each_on_the_one_before() {
    let engine = engine();
    let song = ProjectState::from_parts(
        [Track::new(TrackId(1), "Kick")],
        [Item::new(ItemId(1), TrackId(1), "audio", 1.0, 1.0)],
    );
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let apart = cody.borrow().apart_on(Arc::new(Slow::default()));
    let nudge = || {
        Action::Arrange(item_editing::ArrangeRequest::ReverseItems {
            on: item_editing::On::items(vec![ItemId(1)]),
        })
    };
    let position = || cody.borrow().project().items.get(ItemId(1)).unwrap().position;
    let ran = apart.run_together(&[to(3.0).into(), nudge(), nudge()]);
    assert!(ran.answer.is_ok() && ran.stepped_from.is_some(), "{:?}", ran.answer);
    assert_eq!(position(), 5.0, "moved, then a second later twice");
    super::common::run(&cody, project::HistoryAction::Undo).expect("undone");
    assert_eq!(position(), 1.0, "all of it by one undo");
    let batch: Vec<Action> = (2..=1001).map(|n| to(f64::from(n)).into()).collect();
    let ran = apart.run_together(&batch);
    assert!(ran.answer.is_ok() && ran.stepped_from.is_some());
    assert_eq!(position(), 1001.0);
    super::common::run(&cody, project::HistoryAction::Undo).expect("batch undone");
    assert_eq!(position(), 1.0);
    // One of them refused: none is made.
    let gone = ItemAction::RemoveItem { id: ItemId(9) };
    assert!(apart.run_together(&[to(3.0).into(), gone.into()]).answer.is_err());
    assert_eq!(position(), 1.0);
}
