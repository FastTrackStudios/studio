//! Take folders and Quick Swipe comps against Logic-made saves that each change
//! one thing: the reference's `TAKES3` chain (see the crate's `NOTICE`; take1,
//! take2 and take3 are 4 bars at 120 bpm and 44.1 kHz, one bar being 3840
//! ticks and 88,200 samples). The expected values are the ones its own tests hold.

use crate::model::SessionModel;
use crate::rec::records;
use crate::takes::{Active, LaneKind, PlaylistKind, SequenceKind, TakeFolder, sequence_kind, take_folders};

const BAR: i64 = 3840;
const SPB: u32 = 88_200;

fn bytes(alt: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/lpfw/TAKES3_{alt}/ProjectData", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn one_folder(alt: &str) -> TakeFolder {
    let data = bytes(alt);
    let mut folders = take_folders(&records(&data).expect("records"));
    assert_eq!(folders.len(), 1, "expected one take folder in {alt}");
    folders.remove(0)
}

/// (start, end, file, trim, length) of each section of a comp
type Cut = (i64, Option<i64>, String, u32, u32);

fn sections(folder: &TakeFolder, letter: char) -> Vec<Cut> {
    let comp = folder.comps.iter().find(|c| c.letter == letter).expect("the comp");
    comp.sections
        .iter()
        .map(|s| {
            let r = &s.region.region;
            (
                s.start_tick,
                s.end_tick,
                r.file.clone().unwrap_or_default(),
                r.trim_in_samples,
                r.length_samples,
            )
        })
        .collect()
}

fn comp_a() -> Vec<Cut> {
    let cut = |start: i64, end: i64, file: &str, trim: u32, len: u32| (start, Some(end), file.to_owned(), trim, len);
    vec![
        cut(0, BAR, "take1.wav", 0, SPB),
        cut(BAR, 2 * BAR, "take2.wav", SPB, SPB),
        cut(2 * BAR, 4 * BAR, "take3.wav", 2 * SPB, 2 * SPB),
    ]
}

#[test]
fn a_packed_take_folder_has_three_take_lanes_and_plays_the_last_take() {
    let f = one_folder("001");
    let takes: Vec<_> = f.takes.iter().map(|t| (t.lane, t.name.as_str(), t.take_number)).collect();
    assert_eq!(takes, [(1, "take1", Some(3)), (2, "take2", Some(2)), (3, "take3", Some(1))]);
    assert_eq!(
        f.active,
        Some(Active {
            kind: LaneKind::Take,
            lane: 3,
            letter: None
        })
    );
    assert!(f.comps.is_empty());
    let playing: Vec<_> = f
        .playing_regions()
        .iter()
        .map(|r| (r.file.clone().unwrap_or_default(), r.position_tick))
        .collect();
    assert_eq!(playing, [("take3.wav".to_owned(), 0)]);
    let data = bytes("001");
    assert_eq!(sequence_kind(&records(&data).unwrap(), f.child_seq), Some(SequenceKind::TakeFolder));
}

#[test]
fn a_quick_swipe_comp_is_cut_sample_exact_from_the_takes() {
    let f = one_folder("003");
    assert_eq!(
        f.active,
        Some(Active {
            kind: LaneKind::Comp,
            lane: 4,
            letter: Some('A')
        })
    );
    assert_eq!(f.comps[0].name, "Comp A");
    assert_eq!(sections(&f, 'A'), comp_a());
    let sources: Vec<_> = f.comps[0].sections.iter().map(|s| s.source_lane).collect();
    assert_eq!(sources, [Some(1), Some(2), Some(3)]);
    assert!(f.takes.iter().all(|t| !t.active), "the takes are inactive once a comp exists");
}

#[test]
fn a_second_comp_is_kept_next_to_the_first_and_the_switch_is_the_active_flag() {
    let f = one_folder("004");
    let letters: Vec<_> = f.comps.iter().map(|c| (c.letter, c.active)).collect();
    assert_eq!(letters, [('A', false), ('B', true)]);
    assert_eq!(sections(&f, 'B'), [(0, Some(4 * BAR), "take2.wav".to_owned(), 0, 4 * SPB)]);
    assert_eq!(sections(&f, 'A'), comp_a());
}

#[test]
fn moving_the_folder_moves_the_folder_and_not_its_folder_relative_contents() {
    let f = one_folder("007");
    assert_eq!(f.position_tick, 2 * BAR);
    assert_eq!(sections(&f, 'A'), comp_a());
}

#[test]
fn logics_own_flatten_equals_the_decoded_active_comp() {
    let playing = {
        let mut p: Vec<_> = one_folder("007")
            .playing_regions()
            .iter()
            .map(|r| (r.position_tick, r.file.clone(), r.trim_in_samples, r.length_samples))
            .collect();
        p.sort();
        p
    };
    let data = bytes("008");
    let recs = records(&data).unwrap();
    assert!(take_folders(&recs).is_empty(), "no folder after Flatten");
    let mut flat: Vec<_> = crate::regions::audio_regions(&recs, &Default::default())
        .iter()
        .map(|r| (r.position_tick, r.file.clone(), r.trim_in_samples, r.length_samples))
        .collect();
    flat.sort();
    assert_eq!(flat, playing);
}

#[test]
fn a_take_folder_is_two_comps_and_three_takes_as_playlists() {
    let playlists = one_folder("007").playlists();
    let got: Vec<_> = playlists.iter().map(|p| (p.kind, p.name.as_str(), p.main)).collect();
    assert_eq!(
        got,
        [
            (PlaylistKind::Comp('A'), "Best", true),
            (PlaylistKind::Comp('B'), "Comp B", false),
            (PlaylistKind::Take(Some(3)), "take1", false),
            (PlaylistKind::Take(Some(2)), "Lead Two", false),
            (PlaylistKind::Take(Some(1)), "take3", false),
        ]
    );
    let ticks: Vec<_> = playlists[0].clips.iter().map(|c| c.position_tick).collect();
    assert_eq!(ticks, [2 * BAR, 3 * BAR, 4 * BAR]);
}

#[test]
fn the_model_plays_the_comp_on_the_folders_track_and_the_lanes_are_not_tracks() {
    let m = SessionModel::from_project_data(&bytes("007"), Some(44_100)).expect("model");
    // The arrange list has the three tracks the session was made with; the folder's lanes are not among them.
    assert_eq!(m.tracks.len(), 3);
    let mut regions: Vec<_> = m
        .audio_regions
        .iter()
        .map(|r| (r.position_tick, r.file.clone().unwrap_or_default(), r.track))
        .collect();
    regions.sort();
    assert_eq!(
        regions,
        [
            (2 * BAR, "take1.wav".to_owned(), 1),
            (3 * BAR, "take2.wav".to_owned(), 1),
            (4 * BAR, "take3.wav".to_owned(), 1)
        ]
    );
    assert!(m.audio_regions.iter().all(|r| r.take_folder == Some(m.take_folders[0].child_seq)));
    assert_eq!(m.take_folders.len(), 1);
    assert_eq!(m.take_folders[0].playlists().len(), 5);
}
