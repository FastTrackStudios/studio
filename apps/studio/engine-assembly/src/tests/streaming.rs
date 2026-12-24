//! The streaming actions by name, as any front end sends them: the quality
//! kept, no songs streamed in, stems once asked, and a song folder prepared
//! to share (its WAV's Ogg Vorbis proxy and peaks made beside it).

use super::studio_parts;
use crate::{Config, Engine, Output};
use action_call::Value as Body;
use actions::{Action, Refusal, Request};
use serde_json::{Value, json};

fn run(engine: &Engine, name: &str, mut value: Value) -> Result<Option<Value>, Refusal> {
    value["action"] = json!(name);
    let body: Body = serde_json::from_value(value.clone()).expect("an object");
    let action = Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}: {value}"));
    engine.run(Request {
        by: session::Author::LOCAL,
        action,
    })
}

#[test]
fn the_streaming_actions_are_served() {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .unwrap();
    assert_eq!(
        run(&engine, "streaming.read_stream_quality", json!({})).unwrap(),
        Some(json!("proxies"))
    );
    assert_eq!(
        run(&engine, "streaming.set_stream_quality", json!({"quality": "full"})).unwrap(),
        Some(json!("full"))
    );
    assert_eq!(
        run(&engine, "streaming.read_stream_quality", json!({})).unwrap(),
        Some(json!("full"))
    );
    assert_eq!(run(&engine, "streaming.read_streams", json!({})).unwrap(), Some(json!([])));
    assert_eq!(
        run(&engine, "streaming.load_multitracks", json!({})).unwrap().unwrap()["stems"],
        json!(true)
    );

    let folder = tempfile::tempdir().unwrap();
    let song = folder.path().join("Same God");
    std::fs::create_dir_all(song.join("Media")).unwrap();
    std::fs::write(song.join("Same God.session"), b"{}").unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(song.join("Media/Keys.wav"), spec).unwrap();
    for n in 0..24_000 {
        writer.write_sample(((n as f32 * 0.06).sin() * 12_000.0) as i16).unwrap();
    }
    writer.finalize().unwrap();
    let path = song.display().to_string();
    let prepared = run(&engine, "streaming.prepare_for_sharing", json!({"path": path}))
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            prepared[0]["title"].clone(),
            prepared[0]["proxies_made"].clone(),
            prepared[0]["peaks_made"].clone()
        ),
        (json!("Same God"), json!(1), json!(1)),
        "{prepared}"
    );
    assert!(song.join("Media/Proxies/Keys.ogg").is_file());
    assert!(
        song.join("Media/Peaks/Keys.wav.sessionpeaks").is_file(),
        "its peaks go with it, though it isn't the open session"
    );
    let again = run(&engine, "streaming.prepare_for_sharing", json!({"path": path}))
        .unwrap()
        .unwrap();
    assert_eq!(
        (again[0]["peaks_made"].clone(), again[0]["peaks_current"].clone()),
        (json!(0), json!(1)),
        "{again}"
    );
    let refused = run(&engine, "streaming.prepare_for_sharing", json!({"path": ""}));
    assert!(
        matches!(refused, Err(Refusal::Streaming(media_streaming::StreamingError::NoPath))),
        "{refused:?}"
    );
}
