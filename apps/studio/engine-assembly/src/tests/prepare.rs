//! Preparing a project with the golden template, through the engine: one
//! step, which one undo takes back; prepared again, no step; opening
//! without it, the file alone.

use super::studio_parts;
use super::template;
use std::path::{Path, PathBuf};
use template::Prepares as _;

use crate::{Config, Engine, EngineAction, Output};
use audio_item::AudioItem;
use item::ItemId;
use project::{HistoryAction, Project, ProjectAction, ProjectState};
use time::SampleRate;
use track::{Track, TrackId};

const RATE: u32 = 48_000;

/// A folder of its own holding a song and its media, removed after.
struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        // Ours, made below; failing to tidy up leaves a few small files.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write_wav(path: &Path, samples: &[f32]) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("our own folder");
    for sample in samples {
        writer.write_sample(*sample).expect("written");
    }
    writer.finalize().expect("written");
}

/// Two seconds of hits at `level`, a hit every quarter second.
fn hits(level: f32) -> Vec<f32> {
    (0..2 * RATE as usize)
        .map(|n| level * (-((n % 12_000) as f32) / 1200.0).exp() * (n as f32 * 0.05).sin())
        .collect()
}

/// same-name's shape, and a click: Click, Bass DI, Bass Amp, as the file
/// has them (no folders, every fader at 0 dB).
fn fixture(name: &str) -> Fixture {
    let folder = std::env::temp_dir().join(format!("studio-engine-prepare-{name}-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("Media")).expect("a temporary folder");
    let mut tracks = Vec::new();
    let mut items = Vec::new();
    for (n, (track, level)) in [("Click", 0.6), ("Bass DI", 0.8), ("Bass Amp", 0.3)].into_iter().enumerate() {
        let file = format!("Media/{n}.wav");
        write_wav(&folder.join(&file), &hits(level));
        tracks.push(Track::new(TrackId(n as u64 + 1), track));
        items.push(AudioItem::new(file).item(ItemId(100 + n as u64), TrackId(n as u64 + 1), 0.0, 2.0));
    }
    let state = ProjectState::from_parts(tracks, items);
    std::fs::write(folder.join("song.json"), serde_json::to_string(&state).expect("a project")).expect("written");
    Fixture(folder)
}

fn opened(fixture: &Fixture) -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        rate: SampleRate::constant(RATE),
        ..Config::default()
    })
    .expect("an offline engine");
    engine.open(&fixture.0.join("song.json")).expect("the fixture opens");
    engine
}

fn names(state: &ProjectState) -> Vec<String> {
    state.tracks.all().iter().map(|t| t.name.clone()).collect()
}

#[test]
fn opening_alone_is_the_file_alone() {
    let fixture = fixture("alone");
    let engine = opened(&fixture);
    let state = engine.project.state();
    assert_eq!(names(&state), ["Click", "Bass DI", "Bass Amp"]);
    assert!(state.tracks.all().iter().all(|t| !state.mixer.strip(t.id).muted));
    assert!(state.routing.sends().is_empty());
}

#[test]
fn preparing_is_one_step_and_one_undo_takes_it_back() {
    let fixture = fixture("undo");
    let engine = opened(&fixture);
    let before = engine.project.state();
    let report = engine.prepare().expect("prepared");
    assert!(report.actions > 10, "{report:?}");
    let after = engine.project.state();
    assert_eq!(
        names(&after),
        [
            "Guide",
            "Click",
            "Bass",
            "Bass DI",
            "Bass Amp",
            "CLICK + GUIDE BUS",
            "MIX BUS",
            "INST BUS",
            "BASS BUS"
        ]
    );
    let click = after.tracks.all().iter().find(|t| t.name == "Click").expect("the click").id;
    assert!(after.mixer.strip(click).muted, "the file's own click");
    let di = AudioItem::from_data(&after.items.get(ItemId(101)).expect("the DI's item").data).expect("audio");
    assert!(di.gain < 1.0, "a loud DI staged down to -10 dBFS: {}", di.gain);
    assert!(
        report.notes.iter().any(|note| note.contains("bass-di heard at")),
        "{:?}",
        report.notes
    );
    // One undo: the file as it opened.
    engine
        .execute(EngineAction::Project(ProjectAction::History(HistoryAction::Undo)))
        .expect("undone");
    let undone = engine.project.state();
    assert_eq!(undone.tracks, before.tracks);
    assert_eq!(undone.mixer, before.mixer);
    assert_eq!(undone.routing, before.routing);
    assert_eq!(undone.effects, before.effects);
    assert_eq!(undone.items, before.items);
}

#[test]
fn preparing_again_takes_no_step() {
    let fixture = fixture("again");
    let engine = opened(&fixture);
    engine.prepare().expect("prepared");
    let once = engine.project.state();
    let again = engine.prepare().expect("prepared again");
    assert_eq!(again.actions, 0, "{:?}", again.notes);
    assert_eq!(engine.project.state(), once);
}
