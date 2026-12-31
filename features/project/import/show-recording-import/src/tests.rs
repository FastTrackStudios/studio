use project::ProjectState;
use show_recording::{Piece, Print, Recorded};

use super::*;

/// A made-up show at 1000 frames a second: its first frame is the clock's
/// 5000, and the sound card was gone from 20 s to 23 s of it.
fn show() -> Show {
    let file = |file: &str, name: &str, of: Source| Recorded {
        file: file.into(),
        name: name.into(),
        of,
    };
    let files = |n: u32| {
        vec![
            file(&format!("Kick-0{n}.wav"), "Kick", Source::Input { channel: 0 }),
            file(&format!("House-0{n}.wav"), "House", Source::Print(Print::House)),
        ]
    };
    let piece = |at, clock, frames, n| Piece {
        at,
        clock: Some(clock),
        frames: Some(frames),
        gaps: vec![],
        files: files(n),
    };
    Show {
        set: "Friday".into(),
        began: 0,
        rate: 1_000,
        log: None,
        pieces: vec![piece(0, 5_000, 20_000, 1), piece(23_000, 25_000, 10_000, 2)],
    }
}

fn line(frame: u64, kind: Kind) -> Line {
    Line { frame, wall: 0, kind }
}

fn song(entry: u64, title: &str) -> Kind {
    Kind::Song {
        entry,
        title: title.into(),
    }
}

fn place(seconds: f64, speed: f64) -> Kind {
    Kind::Place { seconds, speed }
}

fn section(name: &str, pass: u32) -> Kind {
    Kind::Section { name: name.into(), pass }
}

fn tempo(bar: f64, bpm: f64, beats: u32) -> Kind {
    Kind::Tempo(Tempo { bar, bpm, beats, unit: 4 })
}

/// The first song begins a second in, its verse (two bars of 2 s) is gone
/// round twice and its chorus once; the second begins at 15 s and goes on
/// after the card came back. Each look is 5 ms late.
fn log() -> Vec<Line> {
    vec![
        line(5_100, Kind::Set { name: "Friday".into() }),
        line(5_100, song(1, "Opener")),
        line(5_100, place(0.0, 0.0)),
        line(6_005, place(0.005, 1.0)),
        line(6_005, tempo(0.0, 120.0, 4)),
        line(6_005, section("Verse", 1)),
        line(10_005, place(0.005, 1.0)),
        line(10_005, tempo(0.0, 120.0, 4)),
        line(10_005, section("Verse", 2)),
        line(
            12_500,
            Kind::Marker {
                id: 9,
                name: "Good one".into(),
            },
        ),
        line(14_005, section("Chorus", 1)),
        line(18_000, place(8.0, 0.0)),
        line(18_500, song(2, "Closer")),
        line(18_500, place(0.0, 0.0)),
        line(20_005, place(0.005, 1.0)),
        line(20_005, tempo(0.0, 90.0, 3)),
        line(20_005, section("Intro", 1)),
        line(25_000, Kind::Device { lost: true }),
        line(25_000, Kind::Device { lost: false }),
        line(33_000, place(13.0, 0.0)),
        line(34_000, Kind::End),
    ]
}

fn imported() -> ProjectState {
    let actions = laid_out(&show(), &log(), Path::new("/shows/friday"));
    ProjectState::default().apply_all(&actions).unwrap()
}

fn regions(song: &ProjectState, lane: u32) -> Vec<(String, f64, f64)> {
    let there = song.marks.regions().iter().filter(|region| region.lane == Some(lane));
    there.map(|region| (region.name.clone(), region.start, region.end)).collect()
}

fn near(found: &[(String, f64, f64)], expected: &[(&str, f64, f64)]) {
    let same = found.len() == expected.len()
        && found
            .iter()
            .zip(expected)
            .all(|((name, start, end), (expected, from, to))| name == expected && (start - from).abs() < 1e-6 && (end - to).abs() < 1e-6);
    assert!(same, "{found:?}");
}

#[test]
fn import_show_lays_out_the_vamp_as_played() {
    let song = imported();
    near(
        &regions(&song, SECTIONS),
        &[
            ("Verse", 1.0, 5.0),
            ("Verse (2)", 5.0, 9.0),
            ("Chorus", 9.0, 13.0),
            ("Intro", 15.0, 31.0),
        ],
    );
    near(&regions(&song, SONGS), &[("Opener", 1.0, 13.0), ("Closer", 15.0, 31.0)]);
    let markers: Vec<(f64, &str)> = song
        .marks
        .markers()
        .iter()
        .map(|marker| (marker.at, marker.name.as_str()))
        .collect();
    assert_eq!(markers, [(7.5, "Good one"), (23.0, "The sound card went")]);
}

#[test]
fn the_bars_are_where_they_were_heard() {
    let tempo = imported().tempo;
    let bar = |at: f64| {
        let position = tempo.bar_at(Seconds(at + 1e-6));
        (position.bar, position.beat)
    };
    let first = bar(1.0).0;
    assert_eq!(bar(3.0), (first + 1, 1));
    assert_eq!(bar(5.0), (first + 2, 1), "round again");
    assert_eq!(bar(11.0), (first + 5, 1));
    assert_eq!((tempo.tempo_at(Seconds(10.0)), tempo.tempo_at(Seconds(16.0))), (120.0, 90.0));
    let second = bar(15.0);
    assert_eq!(second.1, 1);
    assert_eq!(bar(17.0), (second.0 + 1, 1), "three beats at 90");
}

#[test]
fn each_source_is_a_track_with_its_files_where_they_were_recorded() {
    let song = imported();
    let names: Vec<&str> = song.tracks.all().iter().map(|track| track.name.as_str()).collect();
    assert_eq!(names, ["Kick", "House"]);
    let on = |track: u64| {
        let mut items: Vec<(String, f64, f64)> = song
            .items
            .all()
            .iter()
            .filter(|item| item.track == TrackId(track))
            .map(|item| (AudioItem::from_data(&item.data).unwrap().source.0, item.position, item.length))
            .collect();
        items.sort_by(|a, b| a.1.total_cmp(&b.1));
        items
    };
    near(
        &on(1),
        &[("/shows/friday/Kick-01.wav", 0.0, 20.0), ("/shows/friday/Kick-02.wav", 23.0, 10.0)],
    );
    let muted = |track| song.mixer.strip(TrackId(track)).muted;
    assert!(muted(2) && !muted(1), "the house is made of the inputs");
}

#[test]
fn a_song_put_in_the_middle_of_a_bar_has_its_next_bar_where_it_was() {
    let lines = [
        line(5_000, song(1, "Opener")),
        line(6_000, place(3.5, 1.0)),
        line(6_000, tempo(2.0, 120.0, 4)),
    ];
    let actions = laid_out(&show(), &lines, Path::new("/s"));
    let tempo = ProjectState::default().apply_all(&actions).unwrap().tempo;
    // Bar 3 of the song, at its 4 s, half a second on.
    assert_eq!(tempo.bar_at(Seconds(1.5 + 1e-6)).beat, 1);
    let points: Vec<f64> = tempo.points().iter().map(|point| point.at).collect();
    assert_eq!(points, [1.0, 1.5]);
}

#[test]
fn a_show_recorded_from_the_middle_of_a_song_begins_there() {
    // The song began 3.25 s before the first frame recorded; its bars are 2 s.
    let lines = [
        line(1_000, song(1, "Opener")),
        line(1_750, place(0.0, 1.0)),
        line(1_750, tempo(0.0, 120.0, 4)),
        line(1_750, section("Intro", 1)),
        line(
            3_000,
            Kind::Marker {
                id: 1,
                name: "Early".into(),
            },
        ),
        line(3_750, section("Verse", 1)),
        line(29_000, section("Chorus", 1)),
        line(50_000, section("Long after", 1)),
    ];
    let actions = laid_out(&show(), &lines, Path::new("/s"));
    let song = ProjectState::default().apply_all(&actions).unwrap();
    near(&regions(&song, SONGS), &[("Opener", 0.0, 33.0)]);
    near(&regions(&song, SECTIONS), &[("Verse", 0.0, 27.0), ("Chorus", 27.0, 33.0)]);
    assert!(song.marks.markers().is_empty());
    assert_eq!(song.tempo.bar_at(Seconds(0.75 + 1e-6)).beat, 1);
    assert_eq!(song.tempo.points()[0].at, 0.0, "its tempo from the first frame");
}

#[test]
fn a_show_with_no_log_is_its_files() {
    let actions = laid_out(&show(), &[], Path::new("/s"));
    let song = ProjectState::default().apply_all(&actions).unwrap();
    assert_eq!(song.items.all().len(), 4);
    assert!(song.marks.regions().is_empty());
}
