//! A sound traced to the master adds up to what the engine plays there.

use serde_json::{Value, json};

use super::gain_staging::tones;
use crate::Engine;

fn call(engine: &Engine, body: Value) -> Value {
    let request = actions::Request::from_value(serde_json::from_value(body).unwrap()).unwrap();
    engine.run(request).unwrap().unwrap_or_default()
}

/// How loud the master is between `from` and `to`, LUFS.
fn heard(engine: &Engine, from: f64, to: f64) -> f64 {
    let span = json!({"from": from, "to": to});
    let measured = call(engine, json!({"action": "listen.measure_mix", "tracks": [1], "span": span}));
    let rows = measured["rows"].as_array().unwrap();
    let master = rows.iter().find(|row| row["track"].is_null()).unwrap();
    master["figures"]["loudness"]["integrated_lufs"].as_f64().unwrap()
}

/// What the trace says happens to 1 kHz on the sound's main way, dB.
fn says(engine: &Engine, at: f64) -> f64 {
    let traced = call(engine, json!({"action": "listen.trace_sound", "tracks": [1], "at": at}));
    let way = &traced["layers"][0]["ways"][0];
    let band = traced["hz"]
        .as_array()
        .unwrap()
        .iter()
        .position(|hz| hz.as_f64() == Some(1000.0))
        .unwrap();
    way["gain_db"].as_f64().unwrap() + way["eq_db"][band].as_f64().unwrap()
}

/// A 1 kHz tone through a trim, an EQ with an output gain, a fader with an
/// envelope, a folder with an EQ and a fader, and the master: the trace's sum
/// is how much louder the master plays it, at two times of the envelope.
#[test]
fn a_trace_adds_up_to_what_the_master_plays() {
    let dir = tempfile::tempdir().unwrap();
    let engine = tones(dir.path(), &[0.05], 6);
    let span = [(3.2, 4.2), (4.8, 5.8)];
    let plain = span.map(|(from, to)| heard(&engine, from, to));
    let eq = |id: &str, gain: f64, output: f64| json!({"id": id, "kind": {"signal": "eq"}, "params": {"on_3": 1.0, "freq_3": 1000.0, "gain_3": gain, "output_gain": output}});
    for action in [
        json!({"action": "track.add_track", "track": {"id": 20, "name": "Folder"}}),
        json!({"action": "track.move_track", "id": 1, "to": 2, "parent": 20}),
        json!({"action": "mixer.set_trim", "id": 1, "db": -3.0}),
        json!({"action": "effects.add_block", "owner": {"track": 1}, "layer": "Main", "block": eq("100", 6.0, 1.5)}),
        json!({"action": "effects.add_block", "owner": {"track": 20}, "layer": "Main", "block": eq("101", -4.0, 0.0)}),
        json!({"action": "mixer.set_volume", "id": 1, "gain": 0.5}),
        json!({"action": "mixer.set_volume", "id": 20, "gain": 1.5}),
        json!({"action": "mixer.set_volume", "id": "master", "gain": 0.9}),
        json!({"action": "automation.add_envelope", "envelope": {"id": 1, "target": {"holder": {"track": 1}, "parameter": "volume"}, "points": [{"at": 0.0, "value": 1.0}, {"at": 4.4, "value": 1.0}, {"at": 4.5, "value": 0.25}]}}),
    ] {
        call(&engine, action);
    }
    for ((from, to), plain) in span.into_iter().zip(plain) {
        let (says, does) = (says(&engine, from), heard(&engine, from, to) - plain);
        assert!((says - does).abs() < 0.1, "at {from}: says {says}, plays {does}");
    }
    let apart = says(&engine, 3.2) - says(&engine, 5.0);
    assert!((apart - 12.04).abs() < 0.01, "a quarter as loud: {apart}");
    // A solo is for listening: the trace is of the mix.
    call(&engine, json!({"action": "mixer.set_solo", "id": 9, "soloed": true}));
    let traced = call(&engine, json!({"action": "listen.trace_sound", "tracks": [1]}));
    assert!(traced["layers"][0]["ways"][0]["gain_db"].is_f64(), "{traced}");
}
