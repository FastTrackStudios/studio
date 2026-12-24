//! The session by name: the engine serves `session.*`, `sync.*`,
//! `connection.*` and `read.get_session` through its session host. Two
//! engines on one in-process network (`carrier-fake`, as the app's relay on
//! 127.0.0.1 would be): one shares, the other connects at its invite, a
//! person joins on one and the other sees them; leaving drops everyone
//! else; an invite beyond 127.0.0.1 is refused. Nothing sleeps.

use super::studio_parts;
use std::sync::Arc;

use crate::{Config, Engine, Output};

fn engine(network: &carrier_fake::FakeNetwork) -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("the offline output always opens");
    engine.set_session_network(Arc::new(network.clone()));
    engine
}

/// Run an action by name as `by` (a person's number, on their own device).
fn run(engine: &Engine, by: u64, json: serde_json::Value) -> Result<Option<serde_json::Value>, actions::Refusal> {
    let mut body = json;
    if by != 0 {
        body["by"] = serde_json::json!({"person": by, "device": 100 + by});
    }
    let body: action_call::Value = serde_json::from_value(body).expect("a body");
    engine.run(actions::Request::from_value(body).expect("a request"))
}

fn people(engine: &Engine) -> Vec<String> {
    let session = run(engine, 0, serde_json::json!({"action": "get_session"}))
        .expect("read")
        .expect("an answer");
    session["people"]
        .as_array()
        .expect("people")
        .iter()
        .map(|person| person["name"].as_str().unwrap_or("?").to_owned())
        .collect()
}

/// Take in what arrived on each, until a round brings nothing.
fn pump(engines: &[&Engine]) {
    for _ in 0..64 {
        let frames: usize = engines.iter().map(|engine| engine.session_host().receive(0.0).frames).sum();
        if frames == 0 {
            return;
        }
    }
    panic!("frames still arriving after 64 rounds");
}

#[test]
fn a_person_joining_one_engine_is_seen_by_the_other_and_leaving_drops_everyone() {
    let network = carrier_fake::FakeNetwork::new();
    let (first, second) = (engine(&network), engine(&network));
    let shared = run(&first, 0, serde_json::json!({"action": "share"}))
        .expect("shares")
        .expect("its status");
    let invite = shared["invite"].as_str().expect("an invite").to_owned();
    assert!(invite.starts_with("127.0.0.1:"), "{invite}");
    run(&second, 0, serde_json::json!({"action": "connect", "invite": invite})).expect("connects");

    run(
        &first,
        1,
        serde_json::json!({"action": "join", "name": "Cody", "role": "leader", "device": "desktop", "at_ms": 0}),
    )
    .expect("joins");
    run(
        &second,
        2,
        serde_json::json!({"action": "join", "name": "Carter", "role": "member", "device": "desktop", "at_ms": 0}),
    )
    .expect("joins");
    pump(&[&first, &second]);
    assert_eq!(people(&first), ["Cody", "Carter"]);
    assert_eq!(people(&second), ["Cody", "Carter"], "the same people on both");

    // The rule holds by name: a member can't take the lead.
    let refused = run(&second, 2, serde_json::json!({"action": "set_role", "person": 2, "role": "leader"}));
    assert!(matches!(refused, Err(actions::Refusal::Session(_))), "{refused:?}");

    run(&second, 0, serde_json::json!({"action": "disconnect"})).expect("leaves");
    assert!(people(&second).is_empty(), "alone: the engine is no one, and everyone else is gone");
}

#[test]
fn only_this_machine_is_reached_and_the_lock_keeps_its_rule() {
    let engine = engine(&carrier_fake::FakeNetwork::new());
    let refused = run(&engine, 0, serde_json::json!({"action": "connect", "invite": "192.168.1.20:4100"}));
    assert!(
        matches!(refused, Err(actions::Refusal::Connection(carrier::CarrierError::NotLoopback))),
        "{refused:?}"
    );
    run(&engine, 0, serde_json::json!({"action": "lock"})).expect("locks");
    assert!(matches!(
        run(&engine, 0, serde_json::json!({"action": "lock"})),
        Err(actions::Refusal::Sync(_))
    ));
    run(&engine, 0, serde_json::json!({"action": "unlock"})).expect("unlocks");
}

/// A person's presence in the arrangement, asked of an engine by a front
/// end with no window (an agent, the command line): kept for them and sent
/// to everyone as theirs. A window's own (zoom) is refused as such, and a
/// presence is a person's: someone not in the session is refused.
#[test]
fn an_agent_s_selection_and_razor_reach_the_others_and_its_zoom_is_a_window_s_own() {
    let network = carrier_fake::FakeNetwork::new();
    let (first, second) = (engine(&network), engine(&network));
    let shared = run(&first, 0, serde_json::json!({"action": "share"}))
        .expect("shares")
        .expect("its status");
    run(&second, 0, serde_json::json!({"action": "connect", "invite": shared["invite"]})).expect("connects");
    run(
        &first,
        7,
        serde_json::json!({"action": "join", "name": "Agent", "role": "member", "device": "desktop", "at_ms": 0}),
    )
    .expect("joins");
    pump(&[&first, &second]);

    run(
        &first,
        7,
        serde_json::json!({"action": "timeline.set_time_selection", "range": {"start": 1.0, "end": 3.0}}),
    )
    .expect("a time selection");
    run(
        &first,
        7,
        serde_json::json!({"action": "timeline.set_razor", "areas": [{"track": 1, "range": {"start": 2.0, "end": 4.0}}]}),
    )
    .expect("a razor area");
    run(&first, 7, serde_json::json!({"action": "timeline.select_items", "items": [10]})).expect("a selection");
    pump(&[&first, &second]);
    let session = run(&second, 0, serde_json::json!({"action": "get_session"}))
        .expect("read")
        .expect("an answer");
    let agent = session["devices"]
        .as_array()
        .expect("devices")
        .iter()
        .find(|device| device["author"]["person"] == 7)
        .expect("the agent's device");
    let timeline = &agent["presence"]["timeline"];
    assert_eq!(
        timeline["time_selection"],
        serde_json::json!({"start": 1.0, "end": 3.0}),
        "{timeline}"
    );
    assert_eq!(
        timeline["razor"],
        serde_json::json!([{"track": 1, "range": {"start": 2.0, "end": 4.0}}])
    );
    assert_eq!(timeline["items"], serde_json::json!([10]));

    let zoom = run(&first, 7, serde_json::json!({"action": "timeline.set_zoom", "zoom": 50.0}));
    assert!(
        matches!(zoom, Err(actions::Refusal::Action(actions::ActionError::WindowsOwn { .. }))),
        "{zoom:?}"
    );
    let nobody = run(&first, 9, serde_json::json!({"action": "timeline.set_edit_cursor", "at": 1.0}));
    assert!(
        matches!(nobody, Err(actions::Refusal::Session(_))),
        "a presence is a person's: {nobody:?}"
    );
}

/// A person's selection in the MIDI editor (#836), asked by name: decided
/// against the item's content by `midi-selection`'s rule (here a filter),
/// kept in their presence and seen by everyone as theirs; it edits nothing.
#[test]
fn a_midi_selection_by_filter_reaches_the_others_and_edits_nothing() {
    use midi_item::{MidiItem, Note, NoteId};
    let network = carrier_fake::FakeNetwork::new();
    let (first, second) = (engine(&network), engine(&network));
    let shared = run(&first, 0, serde_json::json!({"action": "share"}))
        .expect("shares")
        .expect("its status");
    run(&second, 0, serde_json::json!({"action": "connect", "invite": shared["invite"]})).expect("connects");
    run(
        &first,
        7,
        serde_json::json!({"action": "join", "name": "Agent", "role": "member", "device": "desktop", "at_ms": 0}),
    )
    .expect("joins");
    run(
        &first,
        0,
        serde_json::json!({"action": "add_track", "track": {"id": 1, "name": "Hats"}}),
    )
    .expect("a track");
    let mut content = MidiItem::new();
    for k in 0..8u64 {
        content
            .notes
            .insert(NoteId(k + 1), Note::new(k as i64 * 240, 120, if k % 2 == 0 { 42 } else { 46 }, 90));
    }
    let item = serde_json::to_value(content.item(item::ItemId(5), track::TrackId(1), 0.0, 2.0)).expect("an item");
    run(&first, 0, serde_json::json!({"action": "add_item", "item": item})).expect("the MIDI item");
    let before = run(&first, 0, serde_json::json!({"action": "get_project"})).ok().flatten();
    pump(&[&first, &second]);

    run(
        &first,
        7,
        serde_json::json!({"action": "midi_selection.select_where", "item": 5, "filter": {"pitches": [46]}}),
    )
    .expect("selected by a filter");
    pump(&[&first, &second]);
    let session = run(&second, 0, serde_json::json!({"action": "get_session"}))
        .expect("read")
        .expect("an answer");
    let agent = session["devices"]
        .as_array()
        .expect("devices")
        .iter()
        .find(|device| device["author"]["person"] == 7)
        .expect("the agent's device");
    assert_eq!(agent["presence"]["midi"]["item"], 5);
    assert_eq!(
        agent["presence"]["midi"]["notes"],
        serde_json::json!([2, 4, 6, 8]),
        "the open hi-hats, seen on the other engine"
    );
    assert_eq!(
        run(&first, 0, serde_json::json!({"action": "get_project"})).ok().flatten(),
        before,
        "selecting edits nothing"
    );

    let missing = run(
        &first,
        7,
        serde_json::json!({"action": "midi_selection.select_notes", "item": 5, "notes": [99]}),
    );
    assert!(matches!(missing, Err(actions::Refusal::MidiSelection(_))), "{missing:?}");
}
