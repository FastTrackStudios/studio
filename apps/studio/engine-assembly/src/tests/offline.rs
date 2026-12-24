//! A project whose media isn't all here: it opens and plays the rest, the
//! missing media is offline, and relinking it by action (one step) plays it.

use super::studio_parts;
use crate::{Config, Engine, Output};
use action_call::Value as Body;
use actions::{Action, Refusal, Request};
use audio_item::AudioItem;
use item::{ItemAction, ItemId};
use media::{Availability, MediaStore as _};
use project::Project;
use serde_json::{Value, json};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

fn run(engine: &Engine, name: &str, mut value: Value) -> Result<Option<Value>, Refusal> {
    value["action"] = json!(name);
    let body: Body = serde_json::from_value(value.clone()).expect("an object");
    let action = Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}: {value}"));
    engine.run(Request {
        by: session::Author::LOCAL,
        action,
    })
}

fn tone(path: &std::path::Path, hz: f32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for n in 0..24_000 {
        writer
            .write_sample((n as f32 * hz * std::f32::consts::TAU / 48_000.0).sin() * 0.25)
            .unwrap();
    }
    writer.finalize().unwrap();
}

/// The left channel's loudest, from the start, for `frames`.
fn loudest(engine: &Engine, frames: u64) -> f32 {
    engine.transport.execute(TransportAction::Seek { seconds: 0.0 }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    let mut samples = Vec::new();
    engine.render_into(frames, &mut samples).unwrap();
    engine.transport.execute(TransportAction::Stop).unwrap();
    samples.iter().step_by(2).fold(0.0, |loudest, sample| loudest.max(sample.abs()))
}

#[test]
fn a_project_with_missing_media_plays_the_rest_and_relinking_plays_it() {
    let folder = tempfile::tempdir().unwrap();
    tone(&folder.path().join("here.wav"), 220.0);
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .unwrap();
    engine.new_session(folder.path()).unwrap();
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Here"),
            }
            .into(),
            TrackAction::AddTrack {
                track: Track::new(TrackId(2), "Gone"),
            }
            .into(),
            ItemAction::AddItem {
                item: AudioItem::new("here.wav").item(ItemId(1), TrackId(1), 0.0, 0.5),
            }
            .into(),
            ItemAction::AddItem {
                item: AudioItem::new("gone.wav").item(ItemId(2), TrackId(2), 0.0, 0.5),
            }
            .into(),
        ])
        .expect("the project takes an item whose media is missing");
    assert_eq!(engine.media.availability("gone.wav".into()), Availability::Offline);
    let alone = loudest(&engine, 12_000);
    assert!(alone > 0.2, "the rest plays: {alone}");

    // Found under another name: relinked, one step, it plays with the rest.
    tone(&folder.path().join("found.wav"), 330.0);
    run(&engine, "audio_item.relink", json!({"from": "gone.wav", "to": "found.wav"})).unwrap();
    assert_eq!(engine.media.availability("found.wav".into()), Availability::Here);
    let together = loudest(&engine, 12_000);
    assert!(together > alone + 0.1, "both play: {together} against {alone}");
    let refused = run(&engine, "audio_item.relink", json!({"from": "gone.wav", "to": "found.wav"}));
    assert!(
        matches!(refused, Err(Refusal::AudioItem(audio_item::AudioItemError::NothingPlays))),
        "{refused:?}"
    );
    run(&engine, "history.undo", json!({})).unwrap();
    assert!(
        engine
            .project
            .state()
            .items
            .all()
            .iter()
            .any(|item| AudioItem::from_data(&item.data).is_some_and(|audio| audio.source.0 == "gone.wav")),
        "one step, undone"
    );
}
