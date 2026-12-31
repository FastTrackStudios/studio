//! `preview.preview_actions` on the engine: it says what running the actions would
//! do and does none of it; what it says is what running them then does.

use std::sync::Arc;

use actions::{
    Action, Class, Request,
    preview::{Preview, Would},
};
use changes::{Changes as _, How, ThingId};
use project::Project as _;
use serde_json::{Value, json};

use super::studio_parts;
use crate::{Config, Engine, Output};

fn act(name: &str, mut value: Value) -> Action {
    value["action"] = json!(name);
    let body: action_call::Value = serde_json::from_value(value).expect("an object");
    Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}"))
}

fn run(engine: &Engine, action: Action) -> Result<Option<Value>, actions::Refusal> {
    engine.run(Request {
        by: session::Author::LOCAL,
        action,
    })
}

/// Two tracks; two items and an EQ on the second, and a send into it.
fn engine() -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output always opens");
    for action in [
        act("track.add_track", json!({ "track": { "id": 1, "name": "Kick" } })),
        act("track.add_track", json!({ "track": { "id": 2, "name": "Snare Top" } })),
        act(
            "item.add_item",
            json!({ "item": { "id": 10, "track": 2, "kind": "audio", "position": 0.0, "length": 1.0 } }),
        ),
        act(
            "item.add_item",
            json!({ "item": { "id": 11, "track": 2, "kind": "audio", "position": 2.0, "length": 1.0 } }),
        ),
        act(
            "effects.add_block",
            json!({ "owner": { "track": 2 }, "layer": "Main", "block": { "id": "7", "kind": { "signal": "eq" } } }),
        ),
    ] {
        let name = action.name();
        run(&engine, action).unwrap_or_else(|why| panic!("{name}: {why}"));
    }
    engine
}

fn preview(engine: &Engine, actions: &[Action]) -> Preview {
    preview_at(engine, actions, None)
}

fn preview_at(engine: &Engine, actions: &[Action], if_revision: Option<u64>) -> Preview {
    let asked = Action::Preview(actions::preview::PreviewAction::PreviewActions {
        actions: actions.to_vec(),
        if_revision,
    });
    let answer = run(engine, asked)
        .expect("a preview answers, a refusal foreseen too")
        .expect("an answer");
    serde_json::from_value(answer).expect("a preview")
}

#[test]
fn a_preview_changes_nothing() {
    let engine = engine();
    run(&engine, act("transport.play", json!({}))).expect("playing");
    let state = engine.project.state();
    let history = || run(&engine, act("project_history_read.list_history", json!({}))).expect("the history");
    let (revision, kept) = (engine.since(None).next, history());
    let mut told = engine.applied();
    let said = preview(
        &engine,
        &[
            act("track.remove_track", json!({ "id": 2 })),
            act("tempo.set_song_tempo", json!({ "bpm": 90.0 })),
        ],
    );
    assert_eq!(said.would, Would::Apply);
    assert_eq!(engine.project.state(), state);
    assert_eq!((engine.since(None).next, history()), (revision, kept), "no revision, no step kept");
    let waker = std::task::Waker::noop();
    let next = told.as_mut().poll_next(&mut std::task::Context::from_waker(waker));
    assert!(next.is_pending(), "nobody told: {next:?}");
    // One undo takes back the last real step, not a preview.
    run(&engine, act("history.undo", json!({}))).expect("undone");
    assert!(engine.project.state().effects.chains().is_empty() && engine.project.state().tracks.all().len() == 2);
}

#[test]
fn a_preview_names_what_removing_a_track_would_destroy() {
    let engine = engine();
    let said = preview(&engine, &[act("track.remove_track", json!({ "id": 2 }))]);
    let destroyed: Vec<(String, Option<ThingId>)> = said.destroys.iter().map(|thing| (thing.kind.clone(), thing.id.clone())).collect();
    for there in [
        ("track", ThingId::Number(2)),
        ("item", ThingId::Number(10)),
        ("item", ThingId::Number(11)),
        ("block", ThingId::Text("7".into())),
    ] {
        assert!(
            destroyed.contains(&(there.0.to_owned(), Some(there.1.clone()))),
            "{there:?} is in {destroyed:?}"
        );
    }
    assert!(
        said.summary.contains("removes track 2 “Snare Top”") && said.summary.contains("2 items"),
        "{}",
        said.summary
    );
    assert_eq!(
        (said.steps.len(), said.steps[0].name.as_str(), said.steps[0].effect),
        (1, "track.remove_track", actions::Effect::Destroys)
    );
    // Added and taken away again: nothing there now is destroyed.
    let both = preview(
        &engine,
        &[
            act("track.add_track", json!({ "track": { "id": 3, "name": "Hat" } })),
            act("track.remove_track", json!({ "id": 3 })),
        ],
    );
    assert_eq!((both.destroys.len(), both.summary.as_str()), (0, "changes nothing"));
    assert_eq!(both.steps[1].touches[0].how, How::Removed);
}

#[test]
fn a_previewed_batch_refused_at_a_step_says_which_and_why() {
    let engine = engine();
    let rename = |id: u64| act("track.rename_track", json!({ "id": id, "name": "Keys" }));
    let said = preview(
        &engine,
        &[
            rename(1),
            rename(2),
            act("track.add_track", json!({ "track": { "id": 3, "name": "Hat" } })),
            rename(9),
            rename(1),
        ],
    );
    let Would::Refuse(why) = &said.would else { panic!("{said:?}") };
    assert_eq!(
        (why.step, why.class, why.see.as_slice()),
        (Some(3), Class::NotFound, ["read.get_project".to_owned()].as_slice())
    );
    assert_eq!(said.steps.len(), 3, "what came before it is said");
    // An effect that doesn't exist is foreseen as an agent's call would be refused.
    let typo = preview(
        &engine,
        &[act(
            "effects.set_block_parameter",
            json!({ "owner": { "track": 2 }, "layer": "Main", "block": "7", "parameter": "gian_1", "value": 1.0 }),
        )],
    );
    assert!(
        matches!(&typo.would, Would::Refuse(why) if why.message.contains("no parameter gian_1")),
        "{typo:?}"
    );
    // Moved on since it was read: refused only where what changed is what
    // would be changed (the last edit was an effect's, on another track).
    let now = engine.since(None).next;
    assert_eq!(preview_at(&engine, &[rename(1)], Some(now - 1)).would, Would::Apply);
    run(&engine, act("track.rename_track", json!({ "id": 1, "name": "Bass" }))).expect("renamed");
    assert!(matches!(preview_at(&engine, &[rename(1)], Some(now)).would, Would::Refuse(why) if why.class == Class::Conflict));
    assert_eq!(preview_at(&engine, &[rename(1)], Some(now + 1)).would, Would::Apply);
    // Nothing asked.
    assert!(matches!(preview(&engine, &[]).would, Would::Refuse(why) if why.class == Class::BadCall));
}

#[test]
fn what_isnt_an_edit_of_the_document_says_it_wasnt_tried() {
    let engine = engine();
    let said = preview(
        &engine,
        &[
            act("transport.play", json!({})),
            act("track.rename_track", json!({ "id": 1, "name": "Kick In" })),
        ],
    );
    assert_eq!(said.would, Would::Apply);
    assert_eq!((said.steps[0].simulated, said.steps[0].touches.len()), (false, 0));
    assert!(said.steps[0].summary.contains("not tried"), "{}", said.steps[0].summary);
    assert_eq!(
        (said.steps[1].simulated, said.steps[1].summary.as_str()),
        (true, "changes track 1 “Kick In”")
    );
}

/// Over a run of edits of many kinds, each previewed and then run: what
/// the preview said it touches is what comparing the document around the
/// run finds.
#[test]
fn what_a_preview_said_is_what_running_it_did() {
    let engine = Arc::new(engine());
    let owner = json!({ "track": 2 });
    let edits = [
        act("mixer.set_volume", json!({ "id": 1, "gain": 0.5 })),
        act("track.move_track", json!({ "id": 2, "to": 0 })),
        act("item.move_item", json!({ "id": 10, "track": 1, "position": 4.0 })),
        act("item.split_item", json!({ "id": 11, "at": 2.5, "new_id": 12 })),
        act("marker.add_marker", json!({ "marker": { "id": 1, "at": 3.0, "name": "Drop" } })),
        act(
            "routing.add_send",
            json!({ "send": { "id": 1, "from": 1, "to": { "track": { "track": 2, "channels": { "start": 0, "count": 2 } } } } }),
        ),
        act(
            "effects.set_block_parameter",
            json!({ "owner": owner, "layer": "Main", "block": "7", "parameter": "gain_1", "value": 3.0 }),
        ),
        act("tempo.set_song_tempo", json!({ "bpm": 90.0 })),
        act("effects.remove_block", json!({ "owner": owner, "layer": "Main", "block": "7" })),
        act("item.remove_item", json!({ "id": 12 })),
        act("track.remove_track", json!({ "id": 2 })),
    ];
    let written = || serde_json::to_value(engine.project.state()).expect("plain data");
    for action in edits {
        let name = action.name();
        let said = preview(&engine, std::slice::from_ref(&action));
        assert_eq!(said.would, Would::Apply, "{name}");
        let before = written();
        run(&engine, action).unwrap_or_else(|why| panic!("{name}: {why}"));
        let did = crate::parts::preview::diff::touched(&before, &written());
        assert!(!did.is_empty(), "{name} does something");
        assert_eq!(said.steps[0].touches, did, "{name}");
    }
}
