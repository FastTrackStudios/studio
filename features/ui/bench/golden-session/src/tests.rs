#[path = "../rebuild/mod.rs"]
mod rebuild;

use super::*;

/// The committed fixture opens with no audio anywhere: Unbreakable's
/// tracks and items, its sections, and peaks for every file an active take
/// plays (the middle and coarse levels).
#[test]
fn the_committed_fixture_opens_and_every_played_file_has_its_peaks() {
    let project = project();
    assert_eq!(project.tracks.all().len(), 139);
    assert_eq!(project.items.all().len(), 25_334);
    assert_eq!(project.tempo.bpm, 160.0);
    let sections: Vec<&str> = project.marks.regions().iter().filter(|region| region.lane == Some(1)).map(|region| region.name.as_str()).collect();
    assert_eq!(sections.first(), Some(&"IN"));
    assert_eq!(sections.last(), Some(&"OUT"));
    let played = played_media(&project);
    assert_eq!(played.len(), 143);
    for id in &played {
        let peaks = peaks(id).unwrap_or_else(|| panic!("{id} has its peaks"));
        assert_eq!(peaks.levels.len(), 2, "{id}: the middle and coarse levels");
        assert!(peaks.levels.iter().all(|level| !level.pairs.is_empty()), "{id}");
    }
    assert!(peaks("Media/no such file.wav").is_none());
}

/// The kit's own tracks are there with their comps: every kit mic's edit
/// (1,402 slices) on its own track.
#[test]
fn the_drum_edit_is_there_mic_by_mic() {
    let project = project();
    let named = |name: &str| project.tracks.all().iter().filter(|track| track.name == name).map(|track| track.id).collect::<Vec<_>>();
    for mic in ["In", "Out", "Top", "Bottom", "T1", "T2", "T3", "T4", "OHs", "Hi Hat", "Ride", "Rooms"] {
        let track = *named(mic).first().unwrap_or_else(|| panic!("a track {mic}"));
        assert_eq!(project.items.on(track).count(), 1_402, "{mic}");
    }
}

/// A peak file's path keeps the id's folders, its `..` dropped.
#[test]
fn a_peak_file_is_kept_under_its_media_id() {
    let folder = Path::new("/f");
    assert_eq!(peaks_path(folder, "Media/Kick.wav"), Path::new("/f/Peaks/Media/Kick.wav.reapeaks"));
    assert_eq!(peaks_path(folder, "../set in stone/Media/44-In.wav"), Path::new("/f/Peaks/set in stone/Media/44-In.wav.reapeaks"));
}

/// On a machine with the source, the committed fixture is what the
/// importer makes of it today, byte for byte; elsewhere this says why it
/// didn't look. (About a minute: it copies and opens a 455 MB session.)
#[test]
fn the_committed_fixture_is_what_the_importer_makes_today() {
    let source = rebuild::source();
    if !source.is_file() {
        eprintln!("skipped: the golden source isn't on this machine ({}); set {SOURCE_ENV} to check against it", source.display());
        return;
    }
    let scratch = std::env::temp_dir().join(format!("golden-check-{}", std::process::id()));
    let built = rebuild::rebuild(&source, &scratch);
    let _ = std::fs::remove_dir_all(&scratch);
    let built = built.unwrap_or_else(|why| panic!("{why}"));
    let committed = session_text_in(&fixture_folder()).expect("the committed session text");
    assert!(built.text == committed, "the session text differs from the importer's: run `just golden` and look at what changed");
    for (id, bytes) in &built.peaks {
        let committed = std::fs::read(peaks_path(&fixture_folder(), id)).unwrap_or_default();
        assert!(*bytes == committed, "{id}'s peaks differ: run `just golden`");
    }
}
