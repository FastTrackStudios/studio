//! Files other programs saved (`interchange`'s fixtures), opened, held to
//! what the reader itself counts in them; and the media inside one, put
//! beside it.

use std::path::{Path, PathBuf};

use interchange::dawproject::{Clip, ClipContent, LaneContent, serialize_with_files};

use super::*;

fn fixtures() -> Vec<PathBuf> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../interchange/tests/fixtures/dawproject");
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder)
        .expect("the fixtures")
        .map(|entry| entry.expect("one").path())
        .filter(|path| path.extension().is_some_and(|ending| ending == "dawproject"))
        .collect();
    found.sort();
    found
}

fn fixture(name: &str) -> DawProject {
    let path = fixtures()
        .into_iter()
        .find(|path| path.file_stem().is_some_and(|stem| stem == name));
    interchange::dawproject::read_project(path.expect(name)).expect(name)
}

fn names(from: &[Source]) -> Vec<String> {
    from.iter()
        .flat_map(|track| {
            let master = track.channel.as_ref().is_some_and(|channel| channel.role == ChannelRole::Master);
            (!master).then(|| track.name.clone()).into_iter().chain(names(&track.children))
        })
        .collect()
}

#[test]
fn every_fixture_opens_with_its_tracks_and_builds_what_it_says() {
    let all = fixtures();
    assert_eq!(all.len(), 20);
    for path in all {
        let file = interchange::dawproject::read_project(&path).expect("it reads");
        let opened = open(&file, Files::AS_NAMED);
        let project = &opened.project;
        let named: Vec<String> = project.tracks.all().iter().map(|track| track.name.clone()).collect();
        assert_eq!(named, names(&file.tracks), "{}", path.display());
        assert_eq!(project.tempo.tempo_at(Seconds(0.0)), file.transport.tempo, "{}", path.display());
        let built = ProjectState::default().apply_all(&opened.actions).expect("it builds");
        assert_eq!(&built, project, "{}", path.display());
        for item in project.items.all() {
            assert!(item.position >= 0.0 && item.length > 0.0, "{}: {item:?}", path.display());
        }
    }
}

/// The clips a lane has, plain ones: no loop, and no clip inside a clip but
/// the one that holds the content.
fn plain(file: &DawProject) -> usize {
    let lanes = file.arrangement.iter().flat_map(|arrangement| &arrangement.lanes);
    lanes
        .filter_map(|lane| match &lane.content {
            LaneContent::Clips(clips) => Some(clips.len()),
            _ => None,
        })
        .sum()
}

#[test]
fn a_clip_is_an_item_where_the_file_has_it() {
    for name in [
        "AudioRAW_BEATS",
        "AudioRAW_SECONDS",
        "AudioWARPED",
        "AudioFILE_WITH_RELATIVE_PATH",
        "MIDI-CC1-AutomationInClips",
    ] {
        let file = fixture(name);
        let opened = open(&file, Files::AS_NAMED);
        assert_eq!(opened.project.items.all().len(), plain(&file), "{name}");
        assert_eq!(plain(&file), 1, "{name}");
    }
}

/// The same clip timed in beats and in seconds lands on the same place.
#[test]
fn beats_and_seconds_say_the_same_place() {
    for (beats, seconds) in [
        ("AudioRAW_BEATS", "AudioRAW_SECONDS"),
        ("AudioRAW_BEATSOffset", "AudioRAW_SECONDSOffset"),
        ("AudioRAW_BEATSWithFades", "AudioRAW_SECONDSWithFades"),
    ] {
        let place = |name: &str| {
            let opened = open(&fixture(name), Files::AS_NAMED);
            assert_eq!(opened.project.items.all().len(), 1, "{name}");
            let item = &opened.project.items.all()[0];
            [item.position, item.length, item.fade_in.seconds, item.fade_out.seconds]
        };
        let (one, other) = (place(beats), place(seconds));
        for (a, b) in one.iter().zip(other) {
            assert!((a - b).abs() < 1e-3, "{beats} {one:?}, {seconds} {other:?}");
        }
    }
}

/// A clip one beat in and one a second in: each begins where its file says,
/// and both play the same length.
#[test]
fn a_clip_begins_at_its_own_time() {
    for (name, beats) in [("AudioRAW_BEATSClipstart", true), ("AudioRAW_SECONDSClipstart", false)] {
        let file = fixture(name);
        let opened = open(&file, Files::AS_NAMED);
        let item = &opened.project.items.all()[0];
        let starts = if beats { 60.0 / file.transport.tempo } else { 1.0 };
        assert!((item.position - starts).abs() < 1e-9, "{name} at {}", item.position);
        assert!((item.length - 3.097).abs() < 1e-3, "{name} for {}", item.length);
    }
}

/// A part of controllers and no notes is a MIDI item with them in it.
#[test]
fn a_clip_of_controllers_alone_is_a_midi_item() {
    let opened = open(&fixture("MIDI-CC1-AutomationInClips"), Files::AS_NAMED);
    let part = midi_item::MidiItem::from_data(&opened.project.items.all()[0].data).expect("MIDI");
    assert!(part.notes.is_empty());
    assert_eq!(part.events.len(), 9);
}

#[test]
fn a_colour_that_isnt_one_is_none() {
    assert_eq!(colour("#FF8000"), Some(0xFF_80_00));
    assert_eq!(colour("#ff800080"), Some(0xFF_80_00), "its opacity isn't kept");
    for text in ["", "#", "FF8000", "#FF80", "#GG8000", "#+F8000", "#é8000"] {
        assert_eq!(colour(text), None, "{text}");
    }
}

#[test]
fn the_media_inside_is_put_beside_it_once() {
    let dir = tempfile::tempdir().expect("a folder");
    let song = dir.path().join("Shore.dawproject");
    let from = fixtures()
        .into_iter()
        .find(|path| path.ends_with("AudioWARPED.dawproject"))
        .expect("it");
    std::fs::copy(from, &song).expect("copied");
    let before = std::fs::read(&song).expect("reads");
    let paths = || {
        let opened = open_file(&song).expect("it opens");
        let media: Vec<String> = opened
            .project
            .items
            .all()
            .iter()
            .filter_map(|item| Some(audio_item::AudioItem::from_data(&item.data)?.source.0))
            .collect();
        assert!(!opened.not_carried.iter().any(|entry| matches!(entry.what, What::Media { .. })));
        media
    };
    assert_eq!(paths(), ["Shore Media/white-glasses.wav"]);
    assert_eq!(paths(), ["Shore Media/white-glasses.wav"], "the one that's there");
    let put = dir.path().join("Shore Media");
    assert_eq!(std::fs::metadata(put.join("white-glasses.wav")).expect("it's there").len(), 546_438);
    assert_eq!(std::fs::read_dir(&put).expect("it lists").count(), 1);

    std::fs::write(put.join("white-glasses.wav"), "somebody's").expect("written");
    assert_eq!(paths(), ["Shore Media/white-glasses 2.wav"], "another of its name is left alone");
    assert_eq!(std::fs::read(put.join("white-glasses.wav")).expect("reads"), b"somebody's");
    assert_eq!(std::fs::read(&song).expect("reads"), before, "only read");
}

#[test]
fn a_file_inside_never_lands_outside_its_folder() {
    let dir = tempfile::tempdir().expect("a folder");
    let song = dir.path().join("in/Song.dawproject");
    std::fs::create_dir_all(dir.path().join("in")).expect("made");
    let files = [
        ("../../up.wav".to_owned(), b"a".to_vec()),
        ("audio/kick.wav".to_owned(), b"b".to_vec()),
    ];
    std::fs::write(&song, serialize_with_files(&fixture("test"), &files).expect("written")).expect("saved");
    assert_eq!(archive::take_out(&song, "../../up.wav").expect("out"), "Song Media/up.wav");
    assert_eq!(
        archive::take_out(&song, "audio/kick.wav").expect("out"),
        "Song Media/audio/kick.wav"
    );
    assert!(!dir.path().join("up.wav").exists() && !dir.path().join("in/up.wav").exists());
    assert!(archive::take_out(&song, "missing.wav").is_err());
    let left: Vec<_> = std::fs::read_dir(dir.path().join("in/Song Media")).expect("it lists").collect();
    assert_eq!(left.len(), 2, "nothing half copied: {left:?}");
}

/// A clip that goes round plays its loop again to its end.
#[test]
fn a_looped_clip_plays_to_its_end() {
    let mut file = fixture("AudioRAW_SECONDS");
    let lanes = file.arrangement.iter_mut().flat_map(|arrangement| &mut arrangement.lanes);
    let clip: &mut Clip = lanes
        .filter_map(|lane| match &mut lane.content {
            LaneContent::Clips(clips) => clips.first_mut(),
            _ => None,
        })
        .next()
        .expect("its clip");
    assert!(!matches!(clip.content, ClipContent::Empty));
    clip.duration = 1.0;
    clip.loop_settings = Some(interchange::dawproject::LoopSettings {
        loop_start: 0.0,
        loop_end: 0.25,
        play_start: 0.0,
    });
    let opened = open(&file, Files::AS_NAMED);
    let end = opened
        .project
        .items
        .all()
        .iter()
        .map(|item| item.position + item.length)
        .fold(0.0, f64::max);
    let start = opened.project.items.all().iter().map(|item| item.position).fold(f64::MAX, f64::min);
    let unit = |at: f64| at * 60.0 / file.transport.tempo;
    let long = end - start;
    assert!((long - 1.0).abs() < 1e-6 || (long - unit(1.0)).abs() < 1e-6, "{long}");
}
