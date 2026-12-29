//! The recent projects' file.

use std::path::{Path, PathBuf};

use crate::{Places, RECENT_FILE};

#[test]
fn a_song_named_from_the_folder_one_is_in_is_the_same_song_in_the_list() {
    let data = tempfile::tempdir().expect("a folder");
    let places = Places {
        songs: PathBuf::new(),
        setlists: PathBuf::new(),
        recent_file: Some(data.path().join(RECENT_FILE)),
        presets: PathBuf::new(),
        person: None,
    };
    let whole = std::env::current_dir().expect("where the test runs").join("Songs/One/Mix");
    places.note(&whole, 1);
    places.note(Path::new("Songs/One/Mix"), 2);
    let noted = places.noted();
    let listed: Vec<_> = noted.list().iter().map(|recent| (recent.path.as_str(), recent.at)).collect();
    assert_eq!(listed, [(whole.to_str().expect("a path as text"), 2)]);
}

#[test]
fn only_the_session_named_by_a_saved_song_inherits_its_id() {
    use crate::{files::Disk, identity};
    let root = tempfile::tempdir().unwrap();
    let song = root.path().join("Paper");
    let mix = song.join("Mix");
    std::fs::create_dir_all(&mix).unwrap();
    let saved = mix.join("Paper.session");
    std::fs::write(&saved, "one").unwrap();
    let read = |path: &Path| {
        identity(&Disk, path, |text| {
            let mut song = song::Song::titled("Paper");
            song.session = Some(song::RelativePath::new(text).ok()?);
            Some(song)
        })
    };
    assert!(read(&mix).is_none());
    let file = song.join("Paper.song");
    std::fs::write(&file, "Mix").unwrap();
    assert!(read(&song).is_none());
    let (first, revision) = read(&mix).unwrap();
    assert!(revision.is_some());
    std::fs::write(&saved, "changed").unwrap();
    let (second, changed) = read(&mix).unwrap();
    assert_eq!(first.id, second.id);
    assert_ne!(revision, changed);
    std::fs::write(&file, ".").unwrap();
    assert!(read(&mix).is_none());
    assert!(read(&song).is_some());
}
