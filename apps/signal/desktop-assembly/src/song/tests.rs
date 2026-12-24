use signal_arrangement_view::patches;

use super::*;

/// A song's session as Session writes one: its markers and regions (a
/// section met twice, `END` at the end), no media.
const SESSION: &str = r#"version 1
tempo {bpm 120, signature 4/4}
markers (
    {id 1, at 0, name COUNT-IN}
    {id 2, at 2, name SONGSTART}
    {id 3, at 34, name "=END"}
)
regions (
    {id 10, start 2, end 10, name Intro, color #38bdf8}
    {id 11, start 10, end 18, name Verse, color #34d399}
    {id 12, start 18, end 26, name Chorus, color #3b82f6}
    {id 13, start 26, end 34, name Verse, color #34d399}
    {id 14, start 34, end 36, name END}
)
"#;

fn cue(section: &str, patch: &str) -> Cue {
    Cue {
        section: section.into(),
        patch: patch.into(),
        alternate: None,
    }
}

fn song_folder() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("a folder");
    let folder = dir.path().join("Song");
    std::fs::create_dir_all(&folder).expect("the song's folder");
    let session = folder.join("Song.session");
    std::fs::write(&session, SESSION).expect("the session");
    (dir, session)
}

#[test]
fn a_session_seeds_the_patch_lane_from_the_cue_sheet() {
    let (dir, session) = song_folder();
    let song = song_on_disk(&session, &dir.path().join("home")).expect("it reads");
    assert_eq!(
        song.markers.iter().map(|marker| marker.name.as_str()).collect::<Vec<_>>(),
        ["COUNT-IN", "SONGSTART", "=END"]
    );
    let parts = patches::parts(&song.base.sections);
    assert_eq!(
        parts.iter().map(|part| part.name.as_str()).collect::<Vec<_>>(),
        ["Intro", "Verse", "Chorus", "Verse (2)"]
    );
    let sheet = CueSheet::parse(
        r#"{"songs": {"Song": [{"section": "Intro", "patch": "Clean"}, {"section": "Chorus", "patch": "Crunch"}, {"section": "Verse (2)", "patch": "Lead"}]}}"#,
    )
    .expect("a sheet");
    let lane = patches::lane(sheet.cues("song"), &parts, &|_| None);
    let items: Vec<_> = lane
        .items
        .iter()
        .map(|item| (item.start, item.length, item.name.as_str()))
        .collect();
    assert_eq!(items, [(2.0, 8.0, "Clean"), (18.0, 8.0, "Crunch"), (26.0, 8.0, "Lead")]);
    assert!(!dir.path().join("home").exists(), "no media: nothing made, nothing written");
}

#[test]
fn an_edit_is_written_back_under_the_songs_title_its_first_write_backed_up() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("cues.json");
    std::fs::write(
        &path,
        r#"{"pedal": "AIRSTEP", "songs": {"Fire": [{"section": "Intro", "patch": "Crunch"}], "Hey!": []}}"#,
    )
    .expect("a sheet");
    let sheet = CueSheet::parse(&std::fs::read_to_string(&path).expect("it reads")).expect("a sheet");
    let next = with_cues(&sheet, "fire", vec![cue("Intro", "Lead"), cue("Chorus", "Crunch")]);
    assert_eq!(next.songs.len(), 2, "the song's own title kept");
    let backed = write_sheet(&path, &next, true).expect("written").expect("backed up");
    assert!(std::fs::read_to_string(&backed).expect("the backup").contains("\"Crunch\"}]"));
    let read = CueSheet::parse(&std::fs::read_to_string(&path).expect("it reads")).expect("a sheet");
    assert_eq!(read, next);
    assert_eq!(read.cues("Fire"), [cue("Intro", "Lead"), cue("Chorus", "Crunch")]);
    assert_eq!(write_sheet(&path, &next, false).expect("written"), None, "backed up once");
}

#[test]
fn a_wavs_peaks_are_made_into_signals_home_never_the_songs_folder() {
    let (dir, session) = song_folder();
    let folder = session.parent().expect("its folder");
    let wav = folder.join("ref.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 8_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&wav, spec).expect("a wav");
    for n in 0..16_000 {
        writer.write_sample(((n % 100) as i16 - 50) * 300).expect("a sample");
    }
    writer.finalize().expect("written");
    let before: Vec<_> = std::fs::read_dir(folder)
        .expect("listed")
        .flatten()
        .map(|entry| entry.file_name())
        .collect();
    let home = dir.path().join("home");
    let peaks = peaks_of(folder, "ref.wav", &home).expect("made");
    assert_eq!(peaks.rate, 8_000);
    let after: Vec<_> = std::fs::read_dir(folder)
        .expect("listed")
        .flatten()
        .map(|entry| entry.file_name())
        .collect();
    assert_eq!(before, after, "the song's folder untouched");
    assert!(home.join(PEAKS).join("Peaks/ref.wav.reapeaks").is_file(), "kept in Signal's home");
}
