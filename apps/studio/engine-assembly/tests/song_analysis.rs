//! `listen.analyze_song` and `listen.measure_sections` on a session: what
//! the session holds first, then what's read from the items' files, kept
//! beside the song and read back.

mod studio_parts;
use std::path::Path;

use actions::{Action, Request};
use audio_item::AudioItem;
use item::{ItemAction, ItemId};
use project::ProjectAction;
use studio_engine::{Config, Engine, EngineAction, Output};
use track::{Track, TrackAction, TrackId};

const RATE: u32 = 48_000;

fn run(engine: &Engine, action: ProjectAction) {
    engine.execute(EngineAction::Project(action)).expect("a project action");
}

fn ask(engine: &Engine, value: serde_json::Value) -> serde_json::Value {
    let body: action_call::Value = serde_json::from_value(value).unwrap();
    engine
        .run(Request {
            by: session::Author::LOCAL,
            action: Action::from_value(body).unwrap(),
        })
        .expect("answered")
        .expect("a value")
}

/// A click (a 5 ms burst) every half second, 4 s.
fn clicks(path: &Path) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for n in 0..RATE as usize * 4 {
        let into = n % (RATE as usize / 2);
        let s = if into < 240 { 0.8 * ((n as f32) * 0.3).sin() } else { 0.0 };
        writer.write_sample(s).unwrap();
    }
    writer.finalize().unwrap();
}

/// At 120 bpm: a "Perc" track whose item starts at 1 s, 0.25 s into the
/// clicks (so they land at 1.25 s, 1.75 s…), regions Intro (0–2 s) and
/// Verse (2–4 s), a kick marker at 1 s and a note at 3 s.
fn song(dir: &Path) -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .unwrap();
    engine.new_session(&dir.join("Song")).unwrap();
    let wav = dir.join("clicks.wav");
    clicks(&wav);
    run(
        &engine,
        ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Perc"),
        }),
    );
    let mut item = AudioItem::new(wav.display().to_string()).item(ItemId(1), TrackId(1), 1.0, 3.0);
    item.offset = 0.25;
    run(&engine, ProjectAction::Item(ItemAction::AddItem { item }));
    for (id, start, end, name) in [(1, 0.0, 2.0, "Intro"), (2, 2.0, 4.0, "Verse")] {
        run(
            &engine,
            ProjectAction::Marker(marker::MarkerAction::AddRegion {
                region: marker::Region::new(marker::MarkId(id), start, end, name),
            }),
        );
    }
    for (id, at, name) in [(3, 1.0, "kick 80%"), (4, 3.0, "drums out")] {
        run(
            &engine,
            ProjectAction::Marker(marker::MarkerAction::AddMarker {
                marker: marker::Marker::new(marker::MarkId(id), at, name),
            }),
        );
    }
    engine
}

#[test]
fn a_song_s_analysis_gives_the_session_s_own_first_then_reads_the_files_once() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    let first = ask(&engine, serde_json::json!({"action": "listen.analyze_song", "track": "perc"}));
    eprintln!("{}", serde_json::to_string(&first).unwrap());
    // The session's own: the kick marker, both regions, the note.
    let session = &first["session"];
    assert_eq!(session["hits"]["pieces"]["kick"].as_array().unwrap().len(), 1);
    assert_eq!(session["hits"]["pieces"]["kick"][0][0], 2.0, "1 s is beat 2 at 120 bpm");
    assert_eq!(session["sections"].as_array().unwrap().len(), 2);
    assert!(session["markers"].as_array().unwrap().iter().any(|m| m["name"] == "drums out"));
    // Read from the file: the item's offset moves the clicks to 1.25 s, 1.75 s…
    assert_eq!(first["cached"], false);
    let hits = first["curves"][0]["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 6, "{hits:?}");
    for (n, hit) in hits.iter().enumerate() {
        let beat = hit[0].as_f64().unwrap();
        assert!((beat - (2.5 + n as f64)).abs() < 0.03, "hit {n} at beat {beat}");
    }
    let sections = first["sections"].as_array().unwrap();
    assert_eq!(sections[0]["tracks"][0]["hits"], 2);
    assert_eq!(sections[1]["tracks"][0]["hits"], 4);
    // Kept beside the song, and read back from there by a fresh engine.
    assert!(dir.path().join("Song/Song.analysis.json").is_file());
    let again = ask(&engine, serde_json::json!({"action": "listen.analyze_song"}));
    assert_eq!(again["cached"], true);
    assert!(again.get("curves").is_none(), "the whole song without a filter: summaries only");
}

#[test]
fn sections_are_measured_from_every_track_when_none_is_named_as_a_voice() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    let measured = ask(&engine, serde_json::json!({"action": "listen.measure_sections"}));
    assert_eq!(measured["measured"], serde_json::json!(["Perc"]));
    assert_eq!(measured["sung_from"], serde_json::json!([]));
    assert_eq!(measured["sections"].as_array().unwrap().len(), 2);
    assert!(measured["note"].as_str().unwrap().contains("every track"));
}
