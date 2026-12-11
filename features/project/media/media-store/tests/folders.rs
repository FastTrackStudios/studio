//! Media is kept by the file it is, not by how a song names it: the same
//! relative name in two songs' folders is two files; a file loaded by its
//! full path (a setlist's songs made ready before they play) is found again
//! when its song names it relatively from its own folder.

use media::MediaStore;
use media_store::FileStore;
use time::SampleRate;

/// `folder/Media/a.ogg`: the tone fixture, or a second of it cut to half
/// (`short`), so the two are told apart by length.
fn song(folder: &std::path::Path, short: bool) {
    std::fs::create_dir_all(folder.join("Media")).unwrap();
    let name = if short { "tone-44100.flac" } else { "tone.ogg" };
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    std::fs::copy(fixture, folder.join("Media/a.ogg")).unwrap();
}

#[test]
fn the_same_name_in_two_folders_is_two_files_and_a_full_path_is_found_by_its_name() {
    let root = tempfile::tempdir().unwrap();
    let (one, two) = (root.path().join("One"), root.path().join("Two"));
    song(&one, false);
    song(&two, true);
    let store = FileStore::new(SampleRate::constant(48_000));
    store.set_folder(one.display().to_string());
    let first = store.load("Media/a.ogg".into()).unwrap();
    store.set_folder(two.display().to_string());
    let second = store.load("Media/a.ogg".into()).unwrap();
    let alone = FileStore::new(SampleRate::constant(48_000));
    let want = alone.load(two.join("Media/a.ogg").display().to_string().as_str().into()).unwrap();
    assert_eq!(second, want, "song two's own file, not song one's of the same name ({first:?})");

    // Made ready by its full path, then named by its song.
    let three = root.path().join("Three");
    song(&three, false);
    let store = FileStore::new(SampleRate::constant(48_000));
    store.load(three.join("Media/a.ogg").display().to_string().as_str().into()).unwrap();
    std::fs::remove_file(three.join("Media/a.ogg")).unwrap();
    store.set_folder(three.display().to_string());
    assert!(store.audio("Media/a.ogg".into()).is_some(), "held from when it was made ready");
    assert!(store.load("Media/a.ogg".into()).is_ok(), "loading it again is free: the file isn't read");
}

/// Made ready as playing would: a file loaded whole is loaded (and held).
#[test]
fn a_file_loaded_whole_is_made_ready_by_loading_it() {
    let root = tempfile::tempdir().unwrap();
    song(root.path(), false);
    let store = FileStore::new(SampleRate::constant(48_000)).streaming(media_store::Streaming::at(SampleRate::constant(48_000)));
    let id: media::MediaId = root.path().join("Media/a.ogg").display().to_string().as_str().into();
    assert_eq!(store.prepare(id.clone()).unwrap(), true, "not a long WAV at the rate: loaded whole");
    assert!(store.audio(id).is_some());
}

/// A mono 16-bit WAV of `seconds` at 48 kHz, written by hand.
fn long_wav(path: &std::path::Path, seconds: u32) {
    let frames = 48_000 * seconds;
    let data = frames * 2;
    let mut bytes = Vec::with_capacity(44 + data as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&48_000u32.to_le_bytes());
    bytes.extend_from_slice(&96_000u32.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    bytes.extend((0..frames).flat_map(|n| (((n % 100) as i16 - 50) * 100).to_le_bytes()));
    std::fs::write(path, bytes).unwrap();
}

/// Made ready as playing would: a long WAV at the store's rate streams,
/// so its window is opened at its start (where a player opens it) and
/// kept: playing it later is handed that window, nothing opened then.
#[test]
fn a_streamed_file_is_made_ready_by_opening_its_window() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("long.wav");
    long_wav(&path, 31);
    let rate = SampleRate::constant(48_000);
    let store = FileStore::new(rate).streaming(media_store::Streaming::at(rate));
    let id: media::MediaId = path.display().to_string().as_str().into();
    assert_eq!(store.prepare(id.clone()).unwrap(), false, "streamed, not loaded whole");
    assert!(store.audio(id.clone()).is_none());
    let opened = store.streamed().0;
    assert_eq!(opened, 1, "its window opened when it was made ready");
    let first = store.stream(id.clone(), 0, media::Way::FORWARD).expect("a window");
    let again = store.stream(id, 0, media::Way::FORWARD).expect("a window");
    assert!(std::sync::Arc::ptr_eq(&first, &again), "the window made ready, handed over");
    assert_eq!(store.streamed().0, opened, "nothing opened when it plays");
}

/// A store keeping only the songs in play (a phone's): the files of a song
/// left behind are let go once nothing plays them, and those still playing
/// stay.
#[test]
fn files_nothing_plays_are_let_go_and_those_playing_kept() {
    let root = tempfile::tempdir().unwrap();
    let (one, two) = (root.path().join("One"), root.path().join("Two"));
    song(&one, false);
    song(&two, true);
    let store = FileStore::new(SampleRate::constant(48_000));
    store.set_folder(one.display().to_string());
    store.load("Media/a.ogg".into()).unwrap();
    store.set_folder(two.display().to_string());
    store.load("Media/a.ogg".into()).unwrap();
    let playing = store.audio("Media/a.ogg".into()).expect("song two's, held");
    assert_eq!(store.forget_unplayed(), 1, "song one's let go");
    assert!(store.audio("Media/a.ogg".into()).is_some(), "song two's still playing: kept");
    store.set_folder(one.display().to_string());
    assert!(store.audio("Media/a.ogg".into()).is_none(), "song one's gone");
    drop(playing);
    assert_eq!(store.forget_unplayed(), 1, "song two's too, once nothing plays it");
}
