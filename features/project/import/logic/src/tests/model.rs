//! The assembled session model on whole sessions.

use crate::model::{SessionModel, read_model};

fn project_data(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/lpfw/{name}/ProjectData", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn a_session_with_audio_on_three_tracks_is_one_timeline_three_tracks_three_regions() {
    let m = SessionModel::from_project_data(&project_data("TEST_exportall_multi"), Some(44_100)).expect("model");
    assert_eq!(m.timeline.tempo_map.len(), 2);
    assert_eq!(m.timeline.meter_map.len(), 2);
    let tracks: Vec<_> = m.tracks.iter().map(|t| (t.number, t.name.as_str())).collect();
    assert_eq!(tracks, [(1, "047"), (2, "048"), (3, "049")]);
    let regions: Vec<_> = m.audio_regions.iter().map(|r| (r.track, r.position_tick)).collect();
    assert_eq!(regions, [(1, 0), (2, 7680), (3, 15_360)]);
    assert!(m.take_folders.is_empty());
}

#[test]
fn a_midi_region_carries_its_notes_and_empty_regions_carry_none() {
    let m = SessionModel::from_project_data(&project_data("F4b_midinotes"), None).expect("model");
    let with_notes: Vec<_> = m.midi_regions.iter().filter(|r| !r.notes.is_empty()).collect();
    assert_eq!(with_notes.len(), 1);
    assert_eq!(
        (with_notes[0].track, with_notes[0].position_tick, with_notes[0].notes.len()),
        (1, 0, 3)
    );
}

#[test]
fn a_bundle_reads_as_a_model_with_the_sample_rate_from_its_metadata() {
    let bundle = format!("{}/tests/fixtures/logic/FileDecrypt.logicx", env!("CARGO_MANIFEST_DIR"));
    let m = read_model(&bundle).expect("fixture reads");
    assert_eq!(m.sample_rate, Some(48_000));
    assert_eq!(m.tracks.len(), 8);
}
