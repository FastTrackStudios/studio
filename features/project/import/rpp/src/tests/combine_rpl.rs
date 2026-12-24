//! Combining an RPL (REAPER Project List) into one RPP: every song on a
//! shared timeline, each under a folder track of its name, the result a
//! valid RPP that parses back.
//!
//! The setlist is the tree's own (`tests/fixtures/setlist`: three songs at
//! 120 bpm 4/4, 90 bpm 3/4 and 140 bpm 4/4), so these always run. The same
//! checks on a real setlist run only when asked: `RPP_REAL_RPL=<file.RPL>
//! cargo test -p rpp --lib tests::combine_rpl -- --ignored` (they were written
//! against a personal setlist of 7 songs, read from a hard-coded path, and
//! passed silently wherever that file wasn't).

use std::path::{Path, PathBuf};

use crate::setlist_rpp::{CombineOptions, SongInfo, combine_rpl};

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/setlist/test_setlist.RPL")
}

/// The real setlist named by `RPP_REAL_RPL`; a test that asked for it and
/// hasn't one fails, saying why.
fn real() -> PathBuf {
    let path = std::env::var_os("RPP_REAL_RPL")
        .map(PathBuf::from)
        .expect("RPP_REAL_RPL names no file: set it to a real .RPL to run this test");
    assert!(path.exists(), "RPP_REAL_RPL names {}, which isn't there", path.display());
    path
}

/// Each song starts at or after the one before ends, by `gap` (seconds).
fn sequential(songs: &[SongInfo], gap: impl Fn(usize) -> f64) {
    for i in 1..songs.len() {
        let prev_end = songs[i - 1].global_start_seconds + songs[i - 1].duration_seconds;
        let between = songs[i].global_start_seconds - prev_end;
        assert!(
            (between - gap(i)).abs() < 1e-6,
            "song {i} ({}) starts {between:.6} s after song {} ends, wanted {:.6}",
            songs[i].name,
            i - 1,
            gap(i)
        );
    }
}

/// What every combined setlist must be: each song named (no brackets),
/// in order, a valid RPP that parses back with a folder track per song,
/// and its items, sources and markers carried.
fn a_valid_combination(rpl: &Path, songs: usize) -> (String, Vec<SongInfo>) {
    let (combined, song_infos) = combine_rpl(rpl, &CombineOptions::default()).expect("combine_rpl failed");
    assert_eq!(song_infos.len(), songs);
    assert!(song_infos.iter().all(|song| !song.name.contains('[')));
    sequential(&song_infos, |_| 0.0);

    assert!(combined.starts_with("<REAPER_PROJECT"));
    assert!(combined.trim_end().ends_with('>'));
    let chunk = crate::read_rpp_chunk(&combined).expect("the combined RPP parses as a chunk tree");
    assert_eq!(chunk.name().as_deref(), Some("REAPER_PROJECT"));
    let project = crate::parse_project_text(&combined).expect("the combined RPP parses as a project");
    let track_names: Vec<&str> = project.tracks.iter().map(|t| t.name.as_str()).collect();
    for song in &song_infos {
        assert!(
            track_names.contains(&song.name.as_str()),
            "a folder track for {:?}: {track_names:?}",
            song.name
        );
    }
    assert!(
        project.tracks.len() >= 2 * songs,
        "a folder and at least one track a song: {} tracks",
        project.tracks.len()
    );
    // Every song's items and sources are carried, one for one.
    let songs_text: Vec<String> = crate::setlist_rpp::parse_rpl(rpl)
        .unwrap()
        .iter()
        .map(|path| std::fs::read_to_string(path).unwrap())
        .collect();
    for (what, pattern) in [("items", "<ITEM"), ("sources", "<SOURCE")] {
        let had: usize = songs_text.iter().map(|text| text.matches(pattern).count()).sum();
        assert_eq!(combined.matches(pattern).count(), had, "the songs' {what}, all carried");
    }
    assert!(combined.contains("MARKER "), "the songs' markers");
    (combined, song_infos)
}

// r[verify combine.rpl-to-rpp]
// r[verify combine.sequential-layout]
// r[verify combine.file-paths]
// r[verify combine.song-folders]
#[test]
fn combine_rpl_produces_valid_rpp() {
    let (_, songs) = a_valid_combination(&fixture(), 3);
    let names: Vec<&str> = songs.iter().map(|song| song.name.as_str()).collect();
    assert_eq!(names, ["song_a", "song_b", "song_c"]);
    assert_eq!(songs[0].global_start_seconds, 0.0);
}

// r[verify combine.gap-measures]
/// Two measures between songs, at the tempo and meter the song that ends
/// ends on: after song A (120 bpm, 4/4) 4 s; after song B (its tempo map
/// ends at 110 bpm; 3/4, its project's meter, as no tempo point has one)
/// 2 × 3 × 60 / 110 s.
#[test]
fn combine_rpl_with_gap() {
    let options = CombineOptions {
        gap_measures: 2,
        trim_to_bounds: false,
    };
    let (_, songs) = combine_rpl(&fixture(), &options).expect("combine_rpl with a gap");
    sequential(&songs, |i| [0.0, 2.0 * 4.0 * 60.0 / 120.0, 2.0 * 3.0 * 60.0 / 110.0][i]);
}

#[test]
#[ignore = "needs RPP_REAL_RPL: a real REAPER project list (the fixture's run above always runs)"]
fn combine_a_real_rpl_produces_valid_rpp() {
    let rpl = real();
    let songs = crate::setlist_rpp::parse_rpl(&rpl).expect("the RPL reads").len();
    let (combined, _) = a_valid_combination(&rpl, songs);
    let output = tempfile::tempdir().unwrap();
    let path = output.path().join("combined.RPP");
    std::fs::write(&path, &combined).unwrap();
    crate::read_rpp_chunk(&std::fs::read_to_string(&path).unwrap()).expect("written and read back, it parses");
}

#[test]
#[ignore = "needs RPP_REAL_RPL: a real REAPER project list (the fixture's run above always runs)"]
fn combine_a_real_rpl_with_gap() {
    let options = CombineOptions {
        gap_measures: 2,
        trim_to_bounds: false,
    };
    let (_, songs) = combine_rpl(&real(), &options).expect("combine_rpl with a gap");
    for i in 1..songs.len() {
        let prev_end = songs[i - 1].global_start_seconds + songs[i - 1].duration_seconds;
        assert!(
            songs[i].global_start_seconds - prev_end > 0.5,
            "two measures between song {} and {i}",
            i - 1
        );
    }
}
