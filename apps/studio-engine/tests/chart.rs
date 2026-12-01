//! The chart beside a song, laid over it when it's prepared (old Studio's
//! prepare at `6985ad98f`: `engine-core/src/prepare.rs:735`, the one `.kf`
//! beside the song, `engine-runtime/src/client/prepare.rs:11`): its
//! sections, tempo and song markers before the guide, so the guide covers
//! the charted sections; the song as long as the chart says. Worked out by
//! hand on chart-repeats' shape: a 16 s bass tone and its chart, with no
//! reference files.

use std::path::{Path, PathBuf};

use audio_item::AudioItem;
use item::ItemId;
use project::{HistoryAction, Project as _, ProjectAction, ProjectState};
use studio_engine::{ChartNote, Config, Engine, EngineAction, Output, PrepareOptions};
use time::{SampleRate, Seconds};
use track::{Track, TrackId};

const RATE: u32 = 48_000;

/// `reference/6985ad98f/sessions/chart-repeats/chart-repeats.kf`: 120 bpm
/// in 4/4 (2 s bars); the verse's first two bars played twice, so it plays
/// 6 bars (0-12 s), the chorus 2 (12-16 s). Written, it ends at 12 s.
const REPEATS: &str = "Repeats - Fixtures\n120bpm 4/4 #C\n\nVS 4\n|: C | G :| F C\n\nCH 2\nF G\n";

/// chart-repeats' song in `dir`: one track, a 55 Hz tone at -12 dB for
/// 16 s, and `charts` beside it (`(file name, text)`).
fn song(dir: &Path, charts: &[(&str, &str)]) -> PathBuf {
    std::fs::create_dir_all(dir.join("Media")).unwrap();
    let spec = hound::WavSpec { channels: 1, sample_rate: RATE, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut writer = hound::WavWriter::create(dir.join("Media/bass.wav"), spec).unwrap();
    let level = 10f64.powf(-12.0 / 20.0);
    for n in 0..16 * RATE {
        writer.write_sample(((std::f64::consts::TAU * 55.0 * f64::from(n) / f64::from(RATE)).sin() * level) as f32).unwrap();
    }
    writer.finalize().unwrap();
    let state = ProjectState::from_parts(
        [Track::new(TrackId(1), "Bass")],
        [AudioItem::new("Media/bass.wav").item(ItemId(1), TrackId(1), 0.0, 16.0)],
    );
    let file = dir.join("chart-repeats.json");
    std::fs::write(&file, serde_json::to_string(&state).unwrap()).unwrap();
    for (name, text) in charts {
        std::fs::write(dir.join(name), text).unwrap();
    }
    file
}

fn opened(file: &Path) -> Engine {
    let engine = studio_engine::start(Config {
        output: Output::Offline,
        rate: SampleRate::constant(RATE),
        ..Config::default()
    })
    .expect("an offline engine");
    engine.open(file).expect("the song opens");
    engine
}

/// The notes of the guide's `role` item, `(seconds to the ms, pitch)`.
fn notes(engine: &Engine, role: &str) -> Vec<(f64, u8)> {
    let state = engine.project.state();
    let track = state.tracks.all().iter().find(|t| t.name == role && t.parent.is_some()).unwrap_or_else(|| panic!("no {role} track")).id;
    let item = state.items.on(track).next().unwrap_or_else(|| panic!("no {role} item"));
    let start = state.tempo.beats_at(Seconds(item.position)).0;
    let mut out: Vec<(f64, u8)> = midi_item::MidiItem::of(item)
        .unwrap()
        .notes
        .values()
        .map(|n| ((state.tempo.seconds_at(time::Beats(start + n.start as f64 / 960.0)).0 * 1000.0).round() / 1000.0, n.pitch))
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    out
}

#[test]
fn the_chart_beside_a_song_lays_its_sections_and_the_guide_covers_them() {
    let dir = tempfile::tempdir().unwrap();
    let file = song(dir.path(), &[("chart-repeats.kf", REPEATS)]);
    let engine = opened(&file);
    let report = engine.prepare_with(PrepareOptions::beside(&file)).unwrap();
    let ChartNote::Applied { sections, bpm, song_start, file: Some(from) } = &report.chart else {
        panic!("not laid: {:?}", report.chart)
    };
    assert_eq!((*sections, *bpm, *song_start), (2, 120.0, 0.0));
    assert!(from.ends_with("chart-repeats.kf"), "{from}");
    let state = engine.project.state();
    let regions: Vec<(&str, f64, f64)> = state.marks.regions().iter().filter(|r| r.lane == Some(1)).map(|r| (r.name.as_str(), r.start, r.end)).collect();
    assert_eq!(regions, [("VS", 0.0, 12.0), ("CH", 12.0, 16.0)], "the verse as long as its repeat plays");
    assert_eq!(state.chart.text.as_deref(), Some(REPEATS));

    // The click: every beat (0.5 s) from 0 to the song's end at 16 s, the
    // bar's first accented (60 a beat, 64 the bar's first).
    let click = notes(&engine, "Click");
    assert_eq!(click.len(), 32);
    assert!(click.iter().enumerate().all(|(k, (at, _))| (*at - k as f64 * 0.5).abs() < 1e-9));
    let accents: Vec<f64> = click.iter().filter(|(_, p)| *p == midi_conventions::click::ACCENT).map(|(at, _)| *at).collect();
    assert_eq!(accents, [0.0, 2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0]);

    // The count: into the chorus over the bar before it (1 2 3 4 from
    // 10 s), then out over the song's last two bars (1 _ 2 _ | 1 2 3 4
    // from 12 s). Nothing into the verse: it starts at the song's start.
    let count: Vec<(f64, u8)> = notes(&engine, "Count").into_iter().map(|(at, p)| (at, midi_conventions::count::number(p).unwrap())).collect();
    assert_eq!(count, [(10.0, 1), (10.5, 2), (11.0, 3), (11.5, 4), (12.0, 1), (13.0, 2), (14.0, 1), (14.5, 2), (15.0, 3), (15.5, 4)]);

    // The cues: the verse at the start, the chorus a bar before it, the
    // ending two bars before the end.
    let cues: Vec<(f64, u8)> = notes(&engine, "Guide");
    assert_eq!(cues, [(0.0, midi_conventions::Cue::Verse.note()), (10.0, midi_conventions::Cue::Chorus.note()), (12.0, midi_conventions::Cue::Ending.note())]);

    // The song is the chart's: to `=END`, 4 s after its last bar.
    let (_, frames) = engine.render_song_wav().unwrap();
    assert_eq!(frames, 20 * u64::from(RATE));
}

#[test]
fn chart_guide_and_template_are_one_step_and_prepared_again_nothing_changes() {
    let dir = tempfile::tempdir().unwrap();
    let file = song(dir.path(), &[("chart-repeats.kf", REPEATS)]);
    let engine = opened(&file);
    let before = engine.project.state();
    engine.prepare_with(PrepareOptions::beside(&file)).unwrap();
    let once = engine.project.state();
    let again = engine.prepare_with(PrepareOptions::beside(&file)).unwrap();
    assert_eq!(again.actions, 0, "{again:?}");
    assert!(matches!(again.chart, ChartNote::AlreadyLaid { .. }), "{:?}", again.chart);
    assert_eq!(engine.project.state(), once);
    engine.execute(EngineAction::Project(ProjectAction::History(HistoryAction::Undo))).unwrap();
    let undone = engine.project.state();
    assert_eq!((undone.marks, undone.tempo, undone.chart, undone.key), (before.marks, before.tempo, before.chart, before.key), "one undo: the song as it opened");
    assert_eq!(undone.tracks, before.tracks);
}

#[test]
fn a_file_that_isn_t_a_chart_is_noted_and_the_song_prepared_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let file = song(dir.path(), &[("notes.kf", "remember to bring the capo\n")]);
    let engine = opened(&file);
    let report = engine.prepare_with(PrepareOptions::beside(&file)).unwrap();
    assert!(matches!(&report.chart, ChartNote::NotApplied { file: Some(_), .. }), "{:?}", report.chart);
    let state = engine.project.state();
    assert!(state.marks.regions().is_empty() && state.chart.text.is_none());
    assert!(report.notes.iter().any(|n| n.contains("no sections")), "no sections, so no guide: {:?}", report.notes);
    assert!(serde_json::to_value(&report).unwrap()["chart"]["chart"] == "not_applied");
}

#[test]
fn two_charts_beside_a_song_lay_neither_and_none_is_no_chart() {
    let dir = tempfile::tempdir().unwrap();
    let file = song(dir.path(), &[("a.kf", REPEATS), ("b.kf", REPEATS)]);
    let report = opened(&file).prepare_with(PrepareOptions::beside(&file)).unwrap();
    assert!(matches!(&report.chart, ChartNote::SeveralCharts { files } if files.len() == 2), "{:?}", report.chart);

    let bare = tempfile::tempdir().unwrap();
    let file = song(bare.path(), &[]);
    let engine = opened(&file);
    assert_eq!(engine.prepare_with(PrepareOptions::beside(&file)).unwrap().chart, ChartNote::NoChart);
    assert_eq!(engine.prepare().unwrap().chart, ChartNote::NoChart, "prepare alone lays no chart");
}
