//! The cue line over a set (#1031): what's queued is called without anybody
//! saying it, and a call goes as it happens.

use call::{CallError, CallNow};
use serde_json::json;

use super::within::{on, playing};
use super::*;

fn now(engine: &Engine) -> CallNow {
    let now = by_name(engine, json!({"action": "get_call"})).unwrap().unwrap();
    serde_json::from_value(now).unwrap()
}

/// What stands, and the bars left.
fn standing(engine: &Engine) -> Option<(String, Option<i32>)> {
    let now = now(engine);
    now.calls.standing.map(|call| (call.text, now.bars_to_go))
}

/// `Chorus` with `bars` to go.
fn line(text: &str, bars: impl Into<Option<i32>>) -> Option<(String, Option<i32>)> {
    Some((text.to_owned(), bars.into()))
}

#[test]
fn a_queued_jump_raises_its_call_and_cancelling_clears_it() {
    let (engine, _root) = playing(None, false);
    let run = |json| by_name(&engine, json).unwrap();
    on(&engine, 0.5);
    assert_eq!(standing(&engine), None);
    let jump = json!({"action": "jump_to_section", "section": 3, "when": "end_of_section"});
    run(jump.clone());
    on(&engine, 0.1);
    assert_eq!(standing(&engine), line("Chorus", 2));
    assert!(now(&engine).calls.standing.unwrap().queued);
    run(json!({"action": "cancel_queued"}));
    on(&engine, 0.1);
    assert_eq!(standing(&engine), None);
    // Let land, it goes as it lands: 0.7 to 2 s, then the chorus from 4.
    run(jump);
    on(&engine, 0.6);
    assert_eq!(standing(&engine), line("Chorus", 1));
    on(&engine, 0.9);
    assert_eq!(standing(&engine), None);
    // Round and round is called till it's let go.
    run(json!({"action": "vamp_section"}));
    on(&engine, 0.1);
    assert_eq!(standing(&engine), line("Vamp", None));
    run(json!({"action": "release_vamp"}));
    on(&engine, 0.1);
    assert_eq!(standing(&engine), None);
}

#[test]
fn a_call_said_goes_as_the_section_ends_and_is_no_part_of_the_song() {
    use project::Project as _;
    let (engine, _root) = playing(None, false);
    let run = |json| by_name(&engine, json);
    on(&engine, 0.5);
    let (before, steps) = (engine.project.state(), engine.project.steps(0, 100));
    run(json!({"action": "say", "kind": "again"})).unwrap();
    assert_eq!(standing(&engine), line("Intro again", 2));
    // Another takes its place, and cleared there's none to clear.
    run(json!({"action": "say", "kind": "out"})).unwrap();
    assert_eq!(standing(&engine), line("Out", 2));
    run(json!({"action": "clear"})).unwrap();
    let refused = run(json!({"action": "clear"})).unwrap_err();
    assert_eq!(refused, actions::Refusal::Call(CallError::NothingStanding));
    run(json!({"action": "say", "kind": "custom", "text": "Last one"})).unwrap();
    run(json!({"action": "say", "kind": "build", "lands_at": 1.0})).unwrap();
    on(&engine, 0.4);
    assert_eq!(standing(&engine), line("Build", 1));
    on(&engine, 0.2);
    assert_eq!(standing(&engine), None);
    assert_eq!(engine.project.state(), before);
    assert_eq!(engine.project.steps(0, 100), steps);
    // Written down: the one that stood, not those replaced at once.
    let log = engine.show_log(0).unwrap();
    let called = log.lines.iter().filter(|line| matches!(line.kind, show_log::Kind::Call { .. }));
    assert_eq!(called.count(), 1);
}

#[test]
fn a_call_goes_with_its_song() {
    let (engine, _root) = playing(None, false);
    on(&engine, 0.5);
    by_name(&engine, json!({"action": "say", "kind": "vamp"})).unwrap();
    on(&engine, 0.1);
    assert_eq!(standing(&engine), line("Vamp", None));
    by_name(&engine, json!({"action": "next_song"})).unwrap();
    on(&engine, 0.1);
    assert_eq!(standing(&engine), None);
}
