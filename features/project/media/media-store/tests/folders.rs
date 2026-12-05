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
