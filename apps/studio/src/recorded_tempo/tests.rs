//! A recorded band with a chart that changes meter: the window on a phone
//! and on a desktop, the map laid from it and undone in one step, and the
//! same for an agent.

mod set;

use audio_item::AudioItem;
use item::ItemId;
use project::{HistoryAction, Project as _, ProjectAction, ProjectState};
use serde_json::json;
use track::{Track, TrackId};

use crate::tests::{
    common::{Room, engine},
    window_point::draw_at,
};

const RATE: u32 = 48_000;
/// Eight bars of four, four of three, four of four.
const CHART: &str = "Turning - Fixtures\n120bpm 4/4 #C\n\nVS 8\nC G C G C G C G\n\nCH 4\nT3/4 F G F G\n\nBR 4\nT4/4 C G C G\n";

fn add(track: &mut [f32], at: f64, seconds: f64, sound: impl Fn(f32) -> f32) {
    let (start, length) = ((at * f64::from(RATE)) as usize, (seconds * f64::from(RATE)) as usize);
    for n in 0..length {
        if let Some(sample) = track.get_mut(start + n) {
            *sample += (1.0 - n as f32 / length as f32) * sound(n as f32 / RATE as f32);
        }
    }
}

fn noise(t: f32) -> f32 {
    ((t * 12_345.678).sin() * 43_758.547).fract() * 2.0 - 1.0
}

/// The band at 116 bpm after two sticks, its files in `folder` and its
/// tracks on `song`; and where bar 1 is.
fn recorded(folder: &std::path::Path, song: ProjectState) -> (ProjectState, f64) {
    let beat = 60.0 / 116.0;
    let first = 1.4 + 2.0 * beat;
    let silent = || vec![0.0_f32; (36.0 * f64::from(RATE)) as usize];
    let mut stems = [("Kick", silent()), ("Snare", silent()), ("Hat", silent()), ("Bass", silent())];
    let tick = |track: &mut [f32], at| add(track, at, 0.02, |t| 0.3 * (-t / 0.005).exp() * noise(t));
    let mut at = first;
    for n in 0..2 {
        tick(&mut stems[2].1, first - f64::from(n + 1) * beat);
    }
    for (bar, beats) in [4; 8].into_iter().chain([3; 4]).chain([4; 4]).enumerate() {
        for pulse in 0..beats {
            tick(&mut stems[2].1, at);
            tick(&mut stems[2].1, at + beat / 2.0);
            if pulse == 0 {
                add(&mut stems[0].1, at, 0.25, |t| 0.9 * (-t / 0.03).exp() * (380.0 * t).sin());
                let hz = if bar % 2 == 0 { 345.0 } else { 461.0 };
                add(&mut stems[3].1, at, 0.6, |t| 0.5 * (-t / 0.25).exp() * (hz * t).sin());
            }
            if pulse % 2 == 1 {
                add(&mut stems[1].1, at, 0.1, |t| 0.7 * (-t / 0.025).exp() * noise(t + 0.3));
            }
            at += beat;
        }
    }
    let mut song = song;
    for (n, (name, samples)) in stems.into_iter().enumerate() {
        let path = folder.join(format!("{name}.wav"));
        audio_files::write_wav_f32(&path, RATE, &[samples]).unwrap();
        let track = TrackId(901 + n as u64);
        let item = AudioItem::new(path.display().to_string()).item(ItemId(9_001 + n as u64), track, 0.0, 36.0);
        let added = [
            track::TrackAction::AddTrack {
                track: Track::new(track, name),
            }
            .into(),
            item::ItemAction::AddItem { item }.into(),
        ];
        song = song.apply_all(&added).unwrap();
    }
    (song, first)
}

fn settle(window: &mut headless_window::Headless, at_ms: f64) {
    for frame in 0..4 {
        window.settle(at_ms + f64::from(frame) * 16.0);
        let _ = window.pixels();
    }
}

fn click(window: &mut headless_window::Headless, selector: &str, at_ms: f64) {
    let at = window.middle(selector).unwrap_or_else(|| panic!("{selector} is drawn"));
    window.down(at, at_ms);
    window.up(at, at_ms + 30.0);
    window.settle(at_ms + 60.0);
    let _ = window.pixels();
}

fn charted() -> ProjectState {
    let mut last = 100;
    let mut fresh = || {
        last += 1;
        last
    };
    let empty = ProjectState::default();
    let applied = chart_apply::apply(CHART, "Turning", &empty, &mut fresh).unwrap();
    empty.apply_all(&applied.actions).unwrap()
}

fn start(song: &ProjectState) -> f64 {
    song.marks.markers().iter().find(|marker| marker.name == "SONGSTART").unwrap().at
}

#[test]
fn a_song_s_tempo_is_taken_from_its_recording_on_phone_and_desktop() {
    for (size, file) in [((402, 874), "a56-tempo-phone.png"), ((1440, 900), "a56-tempo.png")] {
        let dir = tempfile::tempdir().unwrap();
        let engine = engine();
        engine.new_session(&dir.path().join("Song")).unwrap();
        let (song, first) = recorded(dir.path(), charted());
        engine.project.execute_all(song.building_actions()).unwrap();
        let mut room = Room::new(engine.clone(), 0);
        let studio = room.join(1, "Someone");
        room.pump();
        let before = engine.project.state();
        let (mut window, screen) = draw_at(studio, "Session", Some(room.hub.clone()), None, size);
        window.in_runtime(|| {
            let mut open = super::OPEN.with(|open| open.borrow().expect("the window's own"));
            dioxus::prelude::WritableExt::set(&mut open, true);
        });
        let mut now = 100.0;
        while window.find("[data-lay-tempo]").is_none() || window.find("[data-tempo-map]").is_none() {
            settle(&mut window, now);
            std::thread::sleep(std::time::Duration::from_millis(50));
            now += 100.0;
            assert!(now < 60_000.0, "it hears the band");
        }
        settle(&mut window, now + 100.0);
        let out = std::path::Path::new(crate::tests::target_tmpdir()).join("recorded-tempo");
        std::fs::create_dir_all(&out).unwrap();
        headless_window::write_png(&out.join(file), &window.pixels()).unwrap();
        assert!(window.find("[data-check=applies]").is_some());
        assert!(
            window.find("[data-differences]").is_some(),
            "the chart says 120, the band plays 116"
        );
        click(&mut window, "[data-lay-tempo]", now + 200.0);
        for n in 0..20 {
            room.pump();
            settle(&mut window, now + 300.0 + f64::from(n) * 100.0);
        }
        let laid = engine.project.state();
        assert_ne!(laid.tempo, before.tempo, "laid");
        assert!((start(&laid) - first).abs() < 0.03, "{} against {first}", start(&laid));
        assert_eq!(
            laid.items.get(ItemId(9_001)),
            before.items.get(ItemId(9_001)),
            "the recording stays"
        );
        // The person who laid it takes it back.
        window.in_runtime(|| screen.run_action(HistoryAction::Undo.into()));
        for n in 0..20 {
            room.pump();
            settle(&mut window, now + 2_500.0 + f64::from(n) * 100.0);
        }
        let back = engine.project.state();
        assert_eq!(
            (&back.tempo, &back.marks, &back.items),
            (&before.tempo, &before.marks, &before.items),
            "one step"
        );
    }
}

#[test]
fn an_agent_lists_the_places_then_lays_the_one_confirmed() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine();
    engine.new_session(&dir.path().join("Song")).unwrap();
    let (song, first) = recorded(dir.path(), charted());
    let (answer, edits) = super::requested(&engine, &song, &json!({})).unwrap();
    assert!(edits.is_empty(), "it only listened");
    assert_eq!(answer["laid"], false);
    let place = &answer["bar_one_may_be"][0];
    assert!((place["at"].as_f64().unwrap() - first).abs() < 0.03, "{answer}");
    assert_eq!(place["because"][0], "2 beats counted before it");
    assert_eq!(answer["map"]["meters"], json!(["4/4", "3/4 from bar 9", "4/4 from bar 13"]));
    let (answer, edits) = super::requested(&engine, &song, &json!({"bar_one": place["beat"]})).unwrap();
    assert_eq!(answer["laid"], true);
    let laid = song.apply_all(&edits).unwrap();
    assert!((start(&laid) - first).abs() < 0.03);
    // A muted track isn't the band's.
    let muted: Vec<ProjectAction> = [901, 902, 903, 904]
        .map(|id| {
            mixer::MixerAction::SetMute {
                id: mixer::StripId::Track(TrackId(id)),
                muted: true,
            }
            .into()
        })
        .into();
    let silent = song.apply_all(&muted).unwrap();
    assert!(
        super::requested(&engine, &silent, &json!({}))
            .unwrap_err()
            .contains("No drums or bass")
    );
}
