//! The song's chart, served and laid.
//!
//! - The chart reads: `read.get_chart` answers the chart the song shows
//!   (generated from its sections until someone charts it, then its own);
//!   `read.get_chart_at` the bar at a time, or where the transport is.
//! - The chart beside a song, laid over it when it's prepared (old
//!   Studio's prepare at `6985ad98f`: `engine-core/src/prepare.rs:735`,
//!   the one `.kf` beside the song, `engine-runtime/src/client/
//!   prepare.rs:11`): its sections, tempo and song markers before the
//!   guide, so the guide covers the charted sections; the song as long as
//!   the chart says. Worked out by hand on chart-repeats' shape: a 16 s
//!   bass tone and its chart, with no reference files.

use super::studio_parts;
use super::template;
use std::path::{Path, PathBuf};
use template::Prepares as _;

use crate::{Config, Engine, EngineAction, Output};
use actions::{Action, Refusal, Request};
use audio_item::AudioItem;
use item::ItemId;
use project::{HistoryAction, Project as _, ProjectAction, ProjectState};
use serde_json::{Value, json};
use song_template::ChartNote;
use time::{SampleRate, Seconds};
use track::{Track, TrackId};

/// An offline engine with the chart part registered, as Studio's is.
fn offline() -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output always opens");
    engine.register(std::sync::Arc::new(chart_part::ChartPart));
    engine
}

#[test]
fn without_the_chart_part_the_charts_actions_are_refused_by_name() {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("offline");
    let why = run(&engine, "read.get_chart", json!({}))
        .expect_err("no chart part here")
        .to_string();
    assert!(why.contains("chart") && why.contains("this app doesn't have"), "{why}");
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
        run(
            &engine,
            "marker.add_region",
            json!({"region": {"id": id, "start": start, "end": end, "name": name}}),
        )
        .expect("a region");
    }
    engine
}

#[test]
fn a_song_nobody_charted_shows_its_sections_and_the_bar_at_a_time() {
    let engine = song();
    let chart = run(&engine, "read.get_chart", json!({})).unwrap().unwrap();
    assert_eq!(chart["source"], json!("generated"), "{chart}");
    assert_eq!(
        chart["sections"],
        json!([{"name": "Intro", "first_bar": 1, "bars": 2}, {"name": "Verse 1", "first_bar": 3, "bars": 4}])
    );
    let place = run(&engine, "read.get_chart_at", json!({"at": 5.0})).unwrap().unwrap();
    assert_eq!(
        (place["bar"]["bar"].clone(), place["bar"]["section"].clone()),
        (json!(3), json!("Verse 1")),
        "{place}"
    );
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
    assert_eq!(
        (place["bar"]["written"].clone(), place["bar"]["pass"].clone()),
        (json!(1), json!(2)),
        "the repeat's second pass: {place}"
    );
}

const RATE: u32 = 48_000;

/// `reference/6985ad98f/sessions/chart-repeats/chart-repeats.kf`: 120 bpm
/// in 4/4 (2 s bars); the verse's first two bars played twice, so it plays
/// 6 bars (0-12 s), the chorus 2 (12-16 s). Written, it ends at 12 s.
const REPEATS: &str = "Repeats - Fixtures\n120bpm 4/4 #C\n\nVS 4\n|: C | G :| F C\n\nCH 2\nF G\n";

/// chart-repeats' song in `dir`: one track, a 55 Hz tone at -12 dB for
/// 16 s, and `charts` beside it (`(file name, text)`).
fn repeats_song(dir: &Path, charts: &[(&str, &str)]) -> PathBuf {
    std::fs::create_dir_all(dir.join("Media")).unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(dir.join("Media/bass.wav"), spec).unwrap();
    let level = 10f64.powf(-12.0 / 20.0);
    for n in 0..16 * RATE {
        writer
            .write_sample(((std::f64::consts::TAU * 55.0 * f64::from(n) / f64::from(RATE)).sin() * level) as f32)
            .unwrap();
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
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        rate: SampleRate::constant(RATE),
        ..Config::default()
    })
    .expect("an offline engine");
    engine.register(std::sync::Arc::new(chart_part::ChartPart));
    engine.open(file).expect("the song opens");
    engine
}

/// The notes of the guide's `role` item, `(seconds to the ms, pitch)`.
fn notes(engine: &Engine, role: &str) -> Vec<(f64, u8)> {
    let state = engine.project.state();
    let track = state
        .tracks
        .all()
        .iter()
        .find(|t| t.name == role && t.parent.is_some())
        .unwrap_or_else(|| panic!("no {role} track"))
        .id;
    let item = state.items.on(track).next().unwrap_or_else(|| panic!("no {role} item"));
    let start = state.tempo.beats_at(Seconds(item.position)).0;
    let mut out: Vec<(f64, u8)> = midi_item::MidiItem::of(item)
        .unwrap()
        .notes
        .values()
        .map(|n| {
            (
                (state.tempo.seconds_at(time::Beats(start + n.start as f64 / 960.0)).0 * 1000.0).round() / 1000.0,
                n.pitch,
            )
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    out
}

/// The Count item's notes, `(seconds to the ms, velocity)`.
fn velocities(engine: &Engine) -> Vec<(f64, u8)> {
    let state = engine.project.state();
    let track = state
        .tracks
        .all()
        .iter()
        .find(|t| t.name == "Count" && t.parent.is_some())
        .expect("the Count track")
        .id;
    let item = state.items.on(track).next().expect("its item");
    let start = state.tempo.beats_at(Seconds(item.position)).0;
    let mut out: Vec<(f64, u8)> = midi_item::MidiItem::of(item)
        .unwrap()
        .notes
        .values()
        .map(|n| {
            (
                (state.tempo.seconds_at(time::Beats(start + n.start as f64 / 960.0)).0 * 1000.0).round() / 1000.0,
                n.velocity,
            )
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

#[test]
fn the_chart_beside_a_song_lays_its_sections_and_the_guide_covers_them() {
    let dir = tempfile::tempdir().unwrap();
    let file = repeats_song(dir.path(), &[("chart-repeats.kf", REPEATS)]);
    let engine = opened(&file);
    let report = engine.prepare_with(template::beside(&file)).unwrap();
    let ChartNote::Applied {
        sections,
        bpm,
        song_start,
        file: Some(from),
        lyrics: None,
    } = &report.chart
    else {
        panic!("not laid: {:?}", report.chart)
    };
    assert_eq!((*sections, *bpm, *song_start), (2, 120.0, 0.0));
    assert!(from.ends_with("chart-repeats.kf"), "{from}");
    let state = engine.project.state();
    let regions: Vec<(&str, f64, f64)> = state
        .marks
        .regions()
        .iter()
        .filter(|r| r.lane == Some(1))
        .map(|r| (r.name.as_str(), r.start, r.end))
        .collect();
    assert_eq!(
        regions,
        [("VS", 0.0, 12.0), ("CH", 12.0, 16.0)],
        "the verse as long as its repeat plays"
    );
    assert_eq!(state.chart.text.as_deref(), Some(REPEATS));

    // The guide as old Studio's song builder read the song: its end at
    // `=END` (20 s), the 4 s after the chorus its ring-out (an `End`
    // section, `builder.rs:900`).
    //
    // The click: every beat (0.5 s) to 20 s, the bar's first accented.
    let click = notes(&engine, "Click");
    assert_eq!(click.len(), 40, "the click runs on to the end of the ring-out");
    assert!(click.iter().enumerate().all(|(k, (at, _))| (*at - k as f64 * 0.5).abs() < 1e-9));
    let accents: Vec<f64> = click
        .iter()
        .filter(|(_, p)| *p == midi_conventions::click::ACCENT)
        .map(|(at, _)| *at)
        .collect();
    assert_eq!(accents, [0.0, 2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0, 18.0]);

    // The count: into the chorus over the bar before it (1 2 3 4 from
    // 10 s), into the ring-out the same (from 14 s), then out over the
    // song's last two bars (1 _ 2 _ | 1 2 3 4 from 16 s). Nothing into the
    // verse (it starts the song), and nothing in 13 s: the count-out is
    // the last two bars before `=END`, not before the chorus's end.
    let counts = notes(&engine, "Count");
    let count: Vec<(f64, u8)> = counts
        .iter()
        .map(|(at, p)| (*at, midi_conventions::count::number(*p).unwrap()))
        .collect();
    assert_eq!(
        count,
        [
            (10.0, 1),
            (10.5, 2),
            (11.0, 3),
            (11.5, 4),
            (14.0, 1),
            (14.5, 2),
            (15.0, 3),
            (15.5, 4),
            (16.0, 1),
            (17.0, 2),
            (18.0, 1),
            (18.5, 2),
            (19.0, 3),
            (19.5, 4)
        ]
    );
    assert!(
        count.iter().all(|(at, _)| !(13.0..14.0).contains(at)),
        "the 13 s case: nothing counted there"
    );

    // The cues: the verse at the start, the chorus a bar before it, the
    // ending two bars before the end, on the ring-out's downbeat. The
    // ring-out isn't announced a bar before it (old Studio's cue for it
    // never became a note), so the count's 1 at 14 s is said, and the one
    // at 16 s gives way to "Ending".
    let cues: Vec<(f64, u8)> = notes(&engine, "Guide");
    assert_eq!(
        cues,
        [
            (0.0, midi_conventions::Cue::Verse.note()),
            (10.0, midi_conventions::Cue::Chorus.note()),
            (16.0, midi_conventions::Cue::Ending.note())
        ]
    );
    let under: Vec<f64> = velocities(&engine)
        .into_iter()
        .filter(|(_, v)| *v == midi_conventions::count::UNDER_CUE_VELOCITY)
        .map(|(at, _)| at)
        .collect();
    assert_eq!(under, [10.0, 16.0], "the counts a cue says");

    // The song is the chart's: to `=END`, 4 s after its last bar.
    let (_, frames) = engine.render_song_wav().unwrap();
    assert_eq!(frames, 20 * u64::from(RATE));
}

#[test]
fn chart_guide_and_template_are_one_step_and_prepared_again_nothing_changes() {
    let dir = tempfile::tempdir().unwrap();
    let file = repeats_song(dir.path(), &[("chart-repeats.kf", REPEATS)]);
    let engine = opened(&file);
    let before = engine.project.state();
    engine.prepare_with(template::beside(&file)).unwrap();
    let once = engine.project.state();
    let again = engine.prepare_with(template::beside(&file)).unwrap();
    assert_eq!(again.actions, 0, "{again:?}");
    assert!(matches!(again.chart, ChartNote::AlreadyLaid { .. }), "{:?}", again.chart);
    assert_eq!(engine.project.state(), once);
    engine
        .execute(EngineAction::Project(ProjectAction::History(HistoryAction::Undo)))
        .unwrap();
    let undone = engine.project.state();
    assert_eq!(
        (undone.marks, undone.tempo, undone.chart, undone.key),
        (before.marks, before.tempo, before.chart, before.key),
        "one undo: the song as it opened"
    );
    assert_eq!(undone.tracks, before.tracks);
}

#[test]
fn a_file_that_isn_t_a_chart_is_noted_and_the_song_prepared_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let file = repeats_song(dir.path(), &[("notes.kf", "remember to bring the capo\n")]);
    let engine = opened(&file);
    let report = engine.prepare_with(template::beside(&file)).unwrap();
    assert!(
        matches!(&report.chart, ChartNote::NotApplied { file: Some(_), .. }),
        "{:?}",
        report.chart
    );
    let state = engine.project.state();
    assert!(state.marks.regions().is_empty() && state.chart.text.is_none());
    assert!(
        report.notes.iter().any(|n| n.contains("no sections")),
        "no sections, so no guide: {:?}",
        report.notes
    );
    assert!(serde_json::to_value(&report).unwrap()["chart"]["chart"] == "not_applied");
}

#[test]
fn two_charts_beside_a_song_lay_neither_and_none_is_no_chart() {
    let dir = tempfile::tempdir().unwrap();
    let file = repeats_song(dir.path(), &[("a.kf", REPEATS), ("b.kf", REPEATS)]);
    let report = opened(&file).prepare_with(template::beside(&file)).unwrap();
    assert!(
        matches!(&report.chart, ChartNote::SeveralCharts { files } if files.len() == 2),
        "{:?}",
        report.chart
    );

    let bare = tempfile::tempdir().unwrap();
    let file = repeats_song(bare.path(), &[]);
    let engine = opened(&file);
    assert_eq!(engine.prepare_with(template::beside(&file)).unwrap().chart, ChartNote::NoChart);
    assert_eq!(engine.prepare().unwrap().chart, ChartNote::NoChart, "prepare alone lays no chart");
}

/// Every file under `from` copied to `to` but the charts (`.kf`).
fn copy_without_charts(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_without_charts(&path, &to.join(entry.file_name()));
        } else if !path.extension().is_some_and(|e| e == "kf") {
            std::fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

#[test]
fn a_session_moved_elsewhere_keeps_its_chart_and_shows_it() {
    // The chart laid is the session's own data (`song_chart`), not the
    // `.kf` it came from: the folder moved without it still has it, and
    // `read.get_chart` reads it.
    let here = tempfile::tempdir().unwrap();
    let file = repeats_song(here.path(), &[("chart-repeats.kf", REPEATS)]);
    let engine = opened(&file);
    engine.new_session(&here.path().join("Song")).unwrap();
    engine.open(&file).unwrap();
    engine.prepare_with(template::beside(&file)).unwrap();
    engine.save().unwrap();

    let elsewhere = tempfile::tempdir().unwrap();
    copy_without_charts(here.path(), elsewhere.path());
    let moved = studio_parts::start(Config {
        output: Output::Offline,
        rate: SampleRate::constant(RATE),
        ..Config::default()
    })
    .unwrap();
    moved.register(std::sync::Arc::new(chart_part::ChartPart));
    moved.open(&elsewhere.path().join("Song")).unwrap();
    assert_eq!(moved.project.state().chart.text.as_deref(), Some(REPEATS));
    let chart = run(&moved, "read.get_chart", json!({})).unwrap().unwrap();
    assert_eq!(chart["source"], json!("chart"), "{chart}");
    assert_eq!(chart["text"], json!(REPEATS));
    assert_eq!(
        chart["sections"],
        json!([{"name": "Verse", "first_bar": 1, "bars": 4}, {"name": "Chorus", "first_bar": 5, "bars": 2}])
    );
    let place = run(&moved, "read.get_chart_at", json!({"at": 13.0})).unwrap().unwrap();
    assert_eq!(
        (place["bar"]["bar"].clone(), place["bar"]["written"].clone()),
        (json!(7), json!(5)),
        "the chorus, after the repeat: {place}"
    );
    // Prepared there, with no `.kf` beside it: nothing to lay, nothing lost.
    let again = moved.prepare_with(template::beside(&elsewhere.path().join("Song"))).unwrap();
    assert_eq!(again.chart, ChartNote::NoChart);
    assert_eq!(moved.project.state().chart.text.as_deref(), Some(REPEATS));
}

/// The song's whole render, both channels.
fn rendered(engine: &Engine) -> Vec<f32> {
    let (wav, _) = engine.render_song_wav().unwrap();
    hound::WavReader::new(std::io::Cursor::new(wav))
        .unwrap()
        .into_samples::<f32>()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn the_chart_s_midi_is_on_a_track_of_its_own_and_sounds_nothing() {
    // The chord notes (octave 4: 60-71) are the guide instrument's click
    // notes: filed under the Guide, or anywhere with an instrument, they'd
    // sound. A prepared, charted song renders exactly as it does with the
    // chart's MIDI taken away.
    let dir = tempfile::tempdir().unwrap();
    let lrc = "[00:00.00]Line one\n[00:02.00]Line two\n[00:05.00]\n[00:06.00]Line three\n";
    let file = repeats_song(dir.path(), &[("chart-repeats.kf", REPEATS), ("chart-repeats.lrc", lrc)]);
    let engine = opened(&file);
    let report = engine.prepare_with(template::beside(&file)).unwrap();
    assert!(
        matches!(&report.chart, ChartNote::Applied { lyrics: Some(from), .. } if from.ends_with("chart-repeats.lrc")),
        "{:?}",
        report.chart
    );
    let state = engine.project.state();
    let keyflow = state
        .tracks
        .all()
        .iter()
        .find(|t| t.name == "Chart")
        .expect("the chart's folder")
        .clone();
    assert_eq!(keyflow.parent, None, "at the top, not filed");
    let chord = state
        .tracks
        .all()
        .iter()
        .find(|t| t.name == "CHORD")
        .expect("its CHORD track")
        .clone();
    assert_eq!(chord.parent, Some(keyflow.id));
    let tops: Vec<&str> = state
        .tracks
        .all()
        .iter()
        .filter(|t| t.parent.is_none())
        .map(|t| t.name.as_str())
        .collect();
    // The music first, then the Guide with the chart beside it, then the
    // buses (`golden.styx`, `order`).
    assert_eq!(&tops[..3], ["Bass", "Guide", "Chart"], "right after the Guide: {tops:?}");
    for id in [keyflow.id, chord.id] {
        assert!(
            state.effects.chain(effect_chains::Owner::Track(id)).is_none(),
            "nothing mixed under the chart's folder"
        );
    }
    let chart_items: Vec<item::ItemId> = state.items.on(chord.id).map(|i| i.id).collect();
    assert_eq!(chart_items.len(), 1);
    let lyrics = state
        .tracks
        .all()
        .iter()
        .find(|t| t.name == "Lyrics" && t.parent == Some(keyflow.id))
        .expect("the Lyrics track")
        .clone();
    assert!(state.effects.chain(effect_chains::Owner::Track(lyrics.id)).is_none());
    let lyric_items: Vec<item::ItemId> = state.items.on(lyrics.id).map(|i| i.id).collect();
    let lines = midi_conventions::lyrics::lines(
        midi_item::MidiItem::of(state.items.get(lyric_items[0]).unwrap())
            .unwrap()
            .events
            .values(),
        i64::MAX,
    );
    assert_eq!(
        lines.iter().map(|l| l.2.as_str()).collect::<Vec<_>>(),
        ["Line one", "Line two", "Line three"]
    );
    let guide = state
        .tracks
        .all()
        .iter()
        .find(|t| t.name == "Guide" && t.parent.is_none())
        .unwrap()
        .id;
    assert!(state.tracks.all().iter().filter(|t| state.tracks.is_within(t.id, guide)).all(|t| {
        state
            .items
            .on(t.id)
            .all(|i| midi_conventions::Role::of(&i.data) != Some(midi_conventions::Role::Chart))
    }));

    let with_chart = rendered(&engine);
    let gone = vec![
        ProjectAction::Item(item::ItemAction::RemoveItem { id: chart_items[0] }),
        ProjectAction::Item(item::ItemAction::RemoveItem { id: lyric_items[0] }),
        ProjectAction::Track(track::TrackAction::RemoveTrack { id: chord.id }),
        ProjectAction::Track(track::TrackAction::RemoveTrack { id: lyrics.id }),
        ProjectAction::Track(track::TrackAction::RemoveTrack { id: keyflow.id }),
    ];
    engine.project.execute_all(gone).unwrap();
    let without = rendered(&engine);
    assert!(with_chart.iter().any(|s| *s != 0.0), "the song sounds");
    assert!(
        with_chart == without,
        "the chart's MIDI and the lyrics change nothing heard: sample for sample"
    );
}

/// A MIDI item on `track` from 0 for `seconds`, each `(quarters, length,
/// pitches)` a chord.
fn midi(id: u64, track: u64, seconds: f64, chords: &[(f64, f64, &[u8])]) -> ProjectAction {
    let mut content = midi_item::MidiItem::new();
    for (start, length, pitches) in chords {
        for pitch in *pitches {
            let note = midi_item::Note::new((start * 960.0) as i64, (length * 960.0) as i64, *pitch, 90);
            content.notes.insert(midi_item::NoteId(content.notes.len() as u64), note);
        }
    }
    ProjectAction::Item(item::ItemAction::AddItem {
        item: content.item(ItemId(id), TrackId(track), 0.0, seconds),
    })
}

#[test]
fn a_song_nobody_charted_shows_the_chords_its_midi_sounds() {
    // 120 in 4/4, a verse of two bars: the pad plays C then F, its bass
    // under it; a kit's MIDI (a stack of kick, snare and hats) and a muted
    // track's are no part of the harmony.
    let engine = offline();
    let track = |id: u64, name: &str, parent: Option<u64>| {
        ProjectAction::Track(track::TrackAction::AddTrack {
            track: Track {
                parent: parent.map(TrackId),
                ..Track::new(TrackId(id), name)
            },
        })
    };
    let mut actions = vec![
        track(1, "Pad", None),
        track(2, "Bass", None),
        track(3, "Drums", None),
        track(4, "Kit", Some(3)),
        track(5, "Sketch", None),
        midi(11, 1, 4.0, &[(0.0, 4.0, &[64, 67]), (4.0, 4.0, &[65, 69])]),
        midi(12, 2, 4.0, &[(0.0, 4.0, &[48]), (4.0, 4.0, &[53])]),
        midi(13, 4, 4.0, &[(0.0, 8.0, &[36, 38, 42])]),
        midi(14, 5, 4.0, &[(0.0, 8.0, &[61, 66, 70])]),
        ProjectAction::Mixer(mixer::MixerAction::SetMute {
            id: mixer::StripId::Track(TrackId(5)),
            muted: true,
        }),
        ProjectAction::SongKey(song_key::SongKeyAction::SetKeyChange {
            change: song_key::KeyChange {
                at: 0.0,
                key: song_key::Key::major(0),
            },
        }),
    ];
    actions.push(ProjectAction::Marker(marker::MarkerAction::AddRegion {
        region: marker::Region::new(marker::MarkId(1), 0.0, 4.0, "Verse"),
    }));
    engine.project.execute_all(actions).unwrap();
    let chart = run(&engine, "read.get_chart", json!({})).unwrap().unwrap();
    assert_eq!(chart["source"], json!("generated"));
    let text = chart["text"].as_str().unwrap();
    assert!(text.contains("#C"), "{text}");
    let bars: Vec<&str> = text
        .lines()
        .skip_while(|l| !l.starts_with("VERSE"))
        .skip(1)
        .filter(|l| !l.is_empty())
        .collect();
    assert_eq!(bars, ["C", "F"], "{text}");
}

#[test]
fn a_chart_edit_is_served_by_name_written_into_the_chart_item_and_read_back() {
    let engine = song();
    let text = "Song - Artist\n120bpm 4/4 #C\n\nVS 4\nC | G | Am | F\n\nCH 2\nF | G\n";
    run(&engine, "song_chart.set_chart", json!({"text": text})).unwrap();
    // A written chart: the first edit makes the chart item and clears the text.
    run(&engine, "chart.set_chord", json!({"bar": 2, "beat": 3, "chord": "Em7"})).expect("served by name");
    let chart = run(&engine, "read.get_chart", json!({})).unwrap().unwrap();
    assert!(chart["text"].as_str().is_some_and(|text| text.contains("Em7")), "{chart}");
    let state = engine.project.state();
    assert_eq!(state.chart.text, None, "the MIDI is the chart now");
    assert!(chart_editing::chart_item(&state).is_some(), "its chart item");
    run(&engine, "chart.name_section", json!({"section": 2, "name": "Tag"})).unwrap();
    let chart = run(&engine, "read.get_chart", json!({})).unwrap().unwrap();
    assert_eq!(chart["sections"][1]["name"], json!("Tag"), "{chart}");
    // Refused by the chart's rule, as a value.
    let refused = run(&engine, "chart.set_chord", json!({"bar": 9, "beat": 1, "chord": "C"})).unwrap_err();
    assert_eq!(refused.to_string(), "there is no bar 9");
}
