//! Comments on the mix between two devices and an agent: what someone says
//! on one is what the agent at the other waits for, and its answer is there
//! at once, under its own name and nobody's undo.

use std::time::Duration;

use actions::{Action, Request};
use agent_socket::Host as _;
use comment::{
    Comment, CommentAction, Moment, Writer,
    ask::{ReviewAction, ReviewQuery},
};
use dioxus::prelude::ReadableExt as _;
use item::{Item, ItemId};
use project::{HistoryAction, Project as _, ProjectState};
use serde_json::Value;
use track::{Track, TrackId};

use super::common::{Room, Window, author, engine, run};
use crate::control::{Host, Inbox, Slot};

fn song() -> ProjectState {
    ProjectState::from_parts(
        [Track::new(TrackId(1), "Voice"), Track::new(TrackId(2), "Bass")],
        [Item::new(ItemId(10), TrackId(1), "audio", 0.0, 8.0)],
    )
}

#[test]
fn the_agent_hears_of_a_comment_left_on_another_device_and_answers_it() {
    let engine = engine();
    engine.project.execute_all(song().building_actions()).expect("the song builds");
    let mut room = Room::new(engine.clone(), 0);
    let (studio, phone) = (room.join(1, "Someone"), room.join(2, "Ada"));
    studio.borrow_mut().set_recorder(engine.clone());
    room.pump();
    let mut window = Window::open_on(studio.clone(), Some(room.hub.clone()), "Session");
    let inbox = Inbox::default();
    let host = Host {
        inbox: inbox.clone(),
        windows: 1,
        engine: engine.clone(),
        shots: None,
        who: None,
    };
    let slot = Slot { inbox, window: 0 };
    let mut ask = |action: Action, meanwhile: &mut dyn FnMut()| -> Value {
        std::thread::scope(|scope| {
            let asked = scope.spawn(|| host.run(None, Request { by: author(1), action }));
            while !asked.is_finished() {
                meanwhile();
                room.pump();
                window.does(|screen| slot.serve(screen, &screen.platform));
                std::thread::park_timeout(Duration::from_millis(1));
            }
            let answer = asked.join().expect("answered").expect("done").expect("says something");
            // What it said reaches the others.
            room.pump();
            answer
        })
    };
    let list = || Action::ReviewRead(ReviewQuery::ListComments { done: false, brief: false });
    let wait = |next: &Value, within| {
        Action::ReviewRead(ReviewQuery::WaitForComments {
            next: next.as_str().map(str::to_owned),
            within: Some(within),
            name: Some("Mixer".to_owned()),
        })
    };

    let none = ask(list(), &mut || {});
    assert_eq!(none["open"], 0);

    // The agent waits; Ada, on her phone, says something a moment later.
    let ada = Writer::person(2, "Ada");
    let said = Comment::new(ada.clone(), 5, Moment::at(3.0), "the voice is too loud").about(Some(TrackId(1)));
    let mut turns = 0;
    let heard = ask(wait(&none["next"], 25), &mut || {
        turns += 1;
        if turns == 20 {
            let comment = said.clone();
            run(&phone, CommentAction::AddComment { comment }).expect("she says it");
        }
    });
    assert!(turns >= 20, "it waited for her");
    assert_eq!(heard["timed_out"], false);
    let told = &heard["comments"][0];
    assert_eq!(
        (told["text"].as_str(), told["by"].as_str()),
        (Some("the voice is too loud"), Some("Ada"))
    );
    assert_eq!(
        (told["at"]["bar"].as_i64(), told["track"]["name"].as_str()),
        (Some(2), Some("Voice"))
    );
    assert_eq!(told["playing"][0]["tracks"][0], "Voice");

    // Its answer is on her phone under its own name.
    let steps = studio.borrow().depth();
    let reply = ReviewAction::Reply {
        to: said.id.clone(),
        text: "down 1.5 dB".to_owned(),
        done: None,
        name: Some("Mixer".to_owned()),
    };
    ask(Action::Review(reply), &mut || {});
    let on_the_phone = || phone.borrow().state().comments;
    let answers = on_the_phone()
        .thread(&said.id)
        .map(|thread| thread.replies.to_vec())
        .unwrap_or_default();
    assert_eq!(answers.len(), 1);
    assert_eq!((answers[0].by.name.as_str(), answers[0].by.agent), ("Mixer", true));

    // What it said itself is no news to it, and no step of the person's
    // whose window it works in.
    let quiet = ask(wait(&heard["next"], 0), &mut || {});
    assert_eq!((quiet["timed_out"].as_bool(), quiet["open"].as_u64()), (Some(true), Some(1)));
    assert_eq!(studio.borrow().depth(), steps);
    assert!(run(&studio, HistoryAction::Undo).is_err(), "nothing of theirs to undo");
    assert_eq!(on_the_phone().all().len(), 2);

    // She ticks it off: nothing is open.
    let done = CommentAction::SetCommentDone {
        id: said.id.clone(),
        done: true,
        by: ada,
    };
    run(&phone, done).expect("ticked");
    let left = ask(list(), &mut || {});
    assert_eq!(left["open"], 0);
    assert_eq!(engine.project.state().comments, on_the_phone(), "one song everywhere");
}

/// The comments have a panel beside the arrangement, by a command of their
/// own, and a pin each in its ruler.
#[test]
fn the_review_panel_opens_by_its_command_with_what_was_said() {
    let engine = engine();
    engine.project.execute_all(song().building_actions()).expect("the song builds");
    let mut room = Room::new(engine.clone(), 0);
    let studio = room.join(1, "Someone");
    room.pump();
    let comment = Comment::new(Writer::person(2, "Ada"), 5, Moment::at(3.0), "the voice is too loud");
    run(&studio, CommentAction::AddComment { comment }).expect("said");
    let mut window = Window::open_on(studio, None, "Session");
    let said = |window: &Window| window.html().contains("the voice is too loud");
    assert!(!said(&window), "the panel is shut");
    for now in [true, false] {
        window.does(|screen| screen.run_named("command.toggle_review"));
        window.settle();
        assert_eq!(said(&window), now, "the command shows it, then hides it");
    }
    assert_eq!(window.does(|screen| screen.refused.peek().clone()), None);
}
