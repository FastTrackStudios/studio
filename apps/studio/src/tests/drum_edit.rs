//! Edits the engine works out (`edit.*`), asked for with a window open: a
//! step of the window's own copy, so its undo takes it back, whoever asked
//! (its own button, or an agent through the control socket).

use std::time::Duration;

use actions::{Action, Request};
use agent_socket::Host as _;
use editing::{ClassLabel, EditGroup, EditGroupId, EditRequest, EditingAction, GroupTrack};
use project::HistoryAction;
use track::{Track, TrackAction, TrackId};

use super::common::{Room, Window, author, engine, run};
use crate::control::{Host, Inbox, Slot};

const GROUP: EditGroupId = EditGroupId(1);

fn place(at: f64) -> Action {
    Action::Edit(EditRequest::AddSnappedEvent {
        group: GROUP,
        class: ClassLabel::new("Kick"),
        at,
        now: false,
        snap: false,
        note: String::new(),
    })
}

#[test]
fn an_edit_an_agent_asks_for_is_the_windows_own_step_to_undo() {
    let engine = engine();
    let mut room = Room::new(engine.clone(), 0);
    let studio = room.join(1, "Someone");
    room.pump();
    let mut group = EditGroup::new(GROUP, "Drums", edit_classes_dsp::presets::drums());
    group.tracks = vec![GroupTrack::new(TrackId(900), [ClassLabel::new("Kick")])];
    run(
        &studio,
        TrackAction::AddTrack {
            track: Track::new(TrackId(900), "Kick In"),
        },
    )
    .expect("a track");
    run(&studio, EditingAction::AddEditGroup { group }).expect("a kit");
    let events = {
        let studio = studio.clone();
        move || studio.borrow().project().editing.group(GROUP).expect("the kit").events.len()
    };
    let mut window = Window::open_on(studio.clone(), Some(room.hub.clone()), "Session");
    let inbox = Inbox::default();
    let host = Host {
        inbox: inbox.clone(),
        windows: 1,
        engine,
        shots: None,
    };
    let slot = Slot { inbox, window: 0 };
    // The agent asks from a thread of its own; the window answers between frames.
    let mut ask = |action: Action| {
        std::thread::scope(|scope| {
            let asked = scope.spawn(|| host.run(None, Request { by: author(1), action }));
            while !asked.is_finished() {
                window.does(|screen| slot.serve(screen, &screen.platform));
                std::thread::park_timeout(Duration::from_millis(1));
            }
            asked.join().expect("answered")
        })
    };
    let answer = ask(place(1.0)).expect("placed").expect("an answer");
    assert_eq!(answer["made"]["editing"], 1, "{answer}");
    ask(place(2.0)).expect("placed");
    assert_eq!(events(), 2);
    ask(Action::History(HistoryAction::Undo)).expect("the last taken back");
    assert_eq!(events(), 1);
    ask(Action::History(HistoryAction::Undo)).expect("and the one before");
    assert_eq!(events(), 0);
    ask(Action::History(HistoryAction::Redo)).expect("made again");
    assert_eq!(events(), 1);
}
