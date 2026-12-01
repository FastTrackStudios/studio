//! The chart reads, served: `read.get_chart` answers the chart the song
//! shows (generated from its sections until someone charts it, then its
//! own); `read.get_chart_at` the bar at a time, or where the transport is.

use actions::{Action, Refusal, Request};
use serde_json::{Value, json};
use studio_engine::{Config, Engine, Output};

fn offline() -> Engine {
    studio_engine::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output always opens")
}

fn run(engine: &Engine, name: &str, mut value: Value) -> Result<Option<Value>, Refusal> {
    value["action"] = json!(name);
    let body: action_call::Value = serde_json::from_value(value.clone()).expect("an object");
    let action = Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}: {value}"));
    engine.run(Request {
        by: session::Author::LOCAL,
        action,
    })
}

/// 120 in 4/4 (2 s bars): an intro of 2 bars, then a verse of 4.
fn song() -> Engine {
    let engine = offline();
    for (id, start, end, name) in [(1, 0.0, 4.0, "Intro"), (2, 4.0, 12.0, "Verse 1")] {
        run(&engine, "marker.add_region", json!({"region": {"id": id, "start": start, "end": end, "name": name}})).expect("a region");
    }
    engine
}

#[test]
fn a_song_nobody_charted_shows_its_sections_and_the_bar_at_a_time() {
    let engine = song();
    let chart = run(&engine, "read.get_chart", json!({})).unwrap().unwrap();
    assert_eq!(chart["source"], json!("generated"), "{chart}");
    assert_eq!(chart["sections"], json!([{"name": "Intro", "first_bar": 1, "bars": 2}, {"name": "Verse 1", "first_bar": 3, "bars": 4}]));
    let place = run(&engine, "read.get_chart_at", json!({"at": 5.0})).unwrap().unwrap();
    assert_eq!((place["bar"]["bar"].clone(), place["bar"]["section"].clone()), (json!(3), json!("Verse 1")), "{place}");
}

#[test]
fn a_written_chart_is_shown_and_followed_where_the_transport_is() {
    let engine = song();
    let text = "Song - Artist\n120bpm 4/4 #C\n\nVS 4\n|: C | G :| F C\n\nCH 2\nF G\n";
    run(&engine, "song_chart.set_chart", json!({"text": text})).unwrap();
    let chart = run(&engine, "read.get_chart", json!({})).unwrap().unwrap();
    assert_eq!(chart["source"], json!("chart"));
    assert_eq!(chart["text"], json!(text));
    run(&engine, "transport.seek", json!({"seconds": 4.5})).unwrap();
    let place = run(&engine, "read.get_chart_at", json!({})).unwrap().unwrap();
    assert_eq!(place["at"], json!(4.5), "where the transport is");
    assert_eq!(place["bar"]["bar"], json!(3));
    assert_eq!((place["bar"]["written"].clone(), place["bar"]["pass"].clone()), (json!(1), json!(2)), "the repeat's second pass: {place}");
}
