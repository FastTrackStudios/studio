//! The arrange list, channel names, mixer strips and plug-ins against real
//! sessions: the reference's fixtures (see the crate's `NOTICE`) and this
//! crate's own `FileDecrypt`, which an older file schema wrote.

use logic::rec::records;
use logic::tracks::{StripKind, Track, arrange_tracks, mixer_strips, plugins};

fn tracks_of(path: &str) -> Vec<Track> {
    let path = format!("{}/tests/fixtures/{path}", env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    arrange_tracks(&records(&bytes).expect("records"))
}

/// (track number, name, strip kind, fader, pan)
fn summary(tracks: &[Track]) -> Vec<(u16, &str, StripKind, u8, u8)> {
    tracks
        .iter()
        .map(|t| {
            let s = t.strip.as_ref().unwrap_or_else(|| panic!("track {} has no strip", t.name));
            (t.number, t.name.as_str(), s.kind, s.fader, s.pan)
        })
        .collect()
}

#[test]
fn audio_tracks_come_back_under_the_names_the_arrange_window_draws() {
    // Logic names a track after the file dropped on it; the strip keeps its own name (`Audio 1`).
    let tracks = tracks_of("lpfw/TEST_exportall_multi/ProjectData");
    assert_eq!(
        summary(&tracks),
        [
            (1, "047", StripKind::Audio, 90, 64),
            (2, "048", StripKind::Audio, 90, 64),
            (3, "049", StripKind::Audio, 90, 64)
        ]
    );
    assert_eq!(tracks[0].strip.as_ref().map(|s| s.name.as_str()), Some("Audio 1"));
}

#[test]
fn regions_count_instrument_and_audio_rows_in_one_list() {
    // The reference's own test puts this session's three audio regions on tracks 5, 6 and 7.
    let tracks = tracks_of("lpfw/F23_av/ProjectData");
    let numbers: Vec<_> = tracks.iter().map(|t| (t.number, t.name.as_str())).collect();
    assert_eq!(
        numbers,
        [
            (1, "Inst 1"),
            (2, "Inst 2"),
            (3, "Inst 3"),
            (4, "Inst 4"),
            (5, "047"),
            (6, "048"),
            (7, "049")
        ]
    );
    let kinds: Vec<_> = tracks.iter().map(|t| t.strip.as_ref().map(|s| s.kind)).collect();
    assert_eq!(kinds[..4], [Some(StripKind::Instrument); 4]);
    assert_eq!(kinds[4..], [Some(StripKind::Audio); 3]);
}

#[test]
fn an_older_file_schema_joins_its_strips_too_and_carries_the_faders_and_pans() {
    let tracks = tracks_of("logic/FileDecrypt.logicx/Alternatives/000/ProjectData");
    assert_eq!(
        summary(&tracks),
        [
            (1, "Sum 2 - Top Level", StripKind::Aux, 90, 64),
            (2, "Summing Group 1 - Indented 2, Child of Sum 2", StripKind::Aux, 90, 64),
            (3, "Audio Track 1", StripKind::Audio, 85, 86),
            (4, "Audio Track 2", StripKind::Audio, 90, 88),
            (5, "Midi Track 1", StripKind::Instrument, 90, 64),
            (6, "Midi Track 2", StripKind::Instrument, 90, 64),
            (7, "Sum 3 Top Level", StripKind::Aux, 90, 64),
            (8, "Audio Track 3", StripKind::Audio, 90, 64)
        ]
    );
}

#[test]
fn the_metronome_plugin_is_found_and_sits_on_an_instrument_strip() {
    let path = format!("{}/tests/fixtures/lpfw/F23_av/ProjectData", env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(path).expect("fixture");
    let recs = records(&bytes).expect("records");
    let found = plugins(&recs);
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].name.as_str(), found[0].native, found[0].preset.as_str()),
        ("Klopfgeist", true, "#default.pst")
    );
    let on = mixer_strips(&recs)
        .into_iter()
        .find(|s| s.slot == found[0].strip)
        .expect("the strip it sits on");
    assert_eq!(on.kind, StripKind::Instrument);
}
