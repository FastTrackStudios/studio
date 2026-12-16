//! Audio regions and MIDI notes against real sessions: the reference's fixtures
//! (see the crate's `NOTICE`), with the values its own tests hold or the files'
//! own audio (a region's length is the file's frame count).

use std::collections::HashSet;

use crate::rec::records;
use crate::regions::{AudioRegion, Note, audio_regions, midi_notes};

fn read(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/lpfw/{name}/ProjectData", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn regions(name: &str) -> Vec<AudioRegion> {
    audio_regions(&records(&read(name)).expect("records"), &HashSet::new())
}

#[test]
fn three_audio_regions_sit_where_logic_placed_them_with_the_length_of_their_files() {
    let found = regions("TEST_exportall_multi");
    // Regions were placed at bar 1, bar 3 beat 2 and bar 6 of the 4/4 then 3/4 song (tick 0, 7680, 15360).
    let got: Vec<_> = found
        .iter()
        .map(|r| {
            (
                r.track,
                r.position_tick,
                r.file.as_deref().unwrap_or(""),
                r.trim_in_samples,
                r.length_samples,
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            (1, 0, "sine_a.wav", 0, 22_050),
            (2, 7680, "sine_b.wav", 0, 66_150),
            (3, 15_360, "sine_c.wav", 0, 132_300)
        ]
    );
    // The sine files are 0.5 s, 1.5 s and 3 s at 44.1 kHz; their `lFuA` says so.
    let frames: Vec<_> = found
        .iter()
        .filter_map(|r| r.file_info.as_ref())
        .map(|i| (i.sample_rate, i.frames, i.folder.as_str()))
        .collect();
    assert_eq!(
        frames,
        [
            (44_100, 22_050, "Audio Files"),
            (44_100, 66_150, "Audio Files"),
            (44_100, 132_300, "Audio Files")
        ]
    );
}

#[test]
fn audio_regions_follow_the_instrument_rows_in_the_track_numbering() {
    // The reference's own test: files 047, 048, 049 on tracks 5, 6, 7, untrimmed, with a length each.
    let found = regions("F23_av");
    let files: Vec<_> = found
        .iter()
        .map(|r| (r.track, r.file.as_deref().unwrap_or("").split('.').next().unwrap_or("")))
        .collect();
    assert_eq!(files, [(5, "047"), (6, "048"), (7, "049")]);
    assert!(found.iter().all(|r| r.trim_in_samples == 0 && r.length_samples > 0));
}

#[test]
fn midi_notes_come_back_in_their_regions_own_time() {
    // F4b holds one region with three notes the reference drew: (tick, pitch, velocity, length).
    let notes = midi_notes(&records(&read("F4b_midinotes")).expect("records"));
    assert_eq!(notes.len(), 1);
    let only = notes.values().next().expect("one region");
    let want = [(0, 36, 32, 240), (960, 60, 64, 480), (1920, 84, 100, 960)];
    let got: Vec<_> = only.iter().map(|n: &Note| (n.tick, n.pitch, n.velocity, n.length)).collect();
    assert_eq!(got, want);
}
