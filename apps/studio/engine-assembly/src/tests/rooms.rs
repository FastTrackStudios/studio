//! The rooms by name: the engine serves `room.*` and `read.get_rooms`
//! from plain files in the folder the configuration names (`room-files`),
//! one Styx file a room; refused as not served until it's told where.

use super::studio_parts;
use crate::{Config, Engine, Output};

fn engine() -> Engine {
    studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("the offline output always opens")
}

fn run(engine: &Engine, json: serde_json::Value) -> Result<Option<serde_json::Value>, actions::Refusal> {
    let body: action_call::Value = serde_json::from_value(json).expect("a body");
    engine.run(actions::Request::from_value(body).expect("a request"))
}

#[test]
fn a_room_made_led_and_loaded_by_name_is_a_file_in_the_rooms_folder() {
    let engine = engine();
    let not_yet = run(&engine, serde_json::json!({"action": "get_rooms"}));
    assert!(
        matches!(not_yet, Err(actions::Refusal::Action(actions::ActionError::NotServed { .. }))),
        "{not_yet:?}"
    );

    let folder = tempfile::tempdir().expect("a folder");
    engine.open_rooms(&folder.path().join("Rooms"));
    run(
        &engine,
        serde_json::json!({"action": "create_room", "id": "sunday-band", "name": "Sunday band", "org": "grace"}),
    )
    .expect("made");
    run(
        &engine,
        serde_json::json!({"action": "lead_room", "room": "sunday-band", "live": {"leader": "Cody", "endpoint": "cody"}}),
    )
    .expect("led");
    run(
        &engine,
        serde_json::json!({"action": "load_into_room", "room": "sunday-band", "endpoint": "cody",
        "loaded": {"kind": "setlist", "path": "Setlists/Sunday.setlist", "title": "Sunday"}}),
    )
    .expect("loaded");
    let refused = run(
        &engine,
        serde_json::json!({"action": "load_into_room", "room": "sunday-band", "endpoint": "carter",
        "loaded": {"kind": "setlist", "path": "x.setlist"}}),
    );
    assert!(
        matches!(refused, Err(actions::Refusal::Room(room::RoomError::NotTheLeader { .. }))),
        "{refused:?}"
    );

    let rooms = run(&engine, serde_json::json!({"action": "get_rooms"}))
        .expect("read")
        .expect("an answer");
    assert_eq!(rooms[0]["live"]["leader"], "Cody");
    assert_eq!(rooms[0]["setlist"]["title"], "Sunday");
    let file = std::fs::read_to_string(folder.path().join("Rooms/sunday-band.room")).expect("the room's file");
    assert!(file.starts_with("version 1\nid sunday-band\n"), "{file}");
}
