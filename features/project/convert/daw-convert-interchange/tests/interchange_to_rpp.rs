//! AAF and DAWproject files convert to a REAPER project that `rpp` reads
//! back, with the tracks and items today's conversion produces (pinned from
//! this code, which is daw-reaper's `project_import` moved). Nothing tested
//! these two paths before.

use rpp::{ReaperProject, parse_rpp_file};

fn convert(name: &str) -> ReaperProject {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = if name.ends_with(".aaf") {
        daw_convert_interchange::aaf_to_rpp(&path)
    } else {
        daw_convert_interchange::dawproject_to_rpp(&path)
    }
    .unwrap_or_else(|e| panic!("{name}: {e}"));
    assert!(text.starts_with("<REAPER_PROJECT"), "{name}: not an RPP");
    let parsed = parse_rpp_file(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
    ReaperProject::from_rpp_project(&parsed).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// (file, tracks, items over all tracks)
/// Both AAF files come out with tracks and no items: that's today's
/// conversion, recorded, not endorsed.
const EXPECTED: &[(&str, usize, usize)] = &[
    ("aaf/DR_Markers.aaf", 1, 0),
    ("aaf/PR_Clip_length_beyond_EOF.aaf", 2, 0),
    ("dawproject/MIDI-CC1-AutomationInClips.dawproject", 2, 1),
    ("dawproject/MIDI-PitchBend-AutomationOnTrack.dawproject", 2, 0),
    ("dawproject/test.dawproject", 4, 3),
    ("dawproject/test-complex.dawproject", 4, 6),
];

#[test]
fn every_interchange_fixture_converts_to_the_same_tracks_and_items() {
    let mut seen = Vec::new();
    for name in [
        "aaf/DR_Markers.aaf",
        "aaf/PR_Clip_length_beyond_EOF.aaf",
        "dawproject/MIDI-CC1-AutomationInClips.dawproject",
        "dawproject/MIDI-PitchBend-AutomationOnTrack.dawproject",
        "dawproject/test.dawproject",
        "dawproject/test-complex.dawproject",
    ] {
        let project = convert(name);
        let items = project.tracks.iter().map(|t| t.items.len()).sum::<usize>();
        seen.push((name, project.tracks.len(), items));
    }
    assert_eq!(seen, EXPECTED);
}
