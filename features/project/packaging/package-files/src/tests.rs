//! Packages made in temporary folders, as a folder and as a zip.

use super::*;
use package::PackedSong;

fn write(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

/// A set of two songs, one with a recording and an accent in its name.
fn made(root: &Path) -> Manifest {
    write(&root.join("Songs/One/One.session"), b"one");
    write(&root.join("Songs/One/media/1-keys.wav"), &[7; 3 << 20]);
    write(&root.join("Songs/Cafe\u{301}/Cafe\u{301}.session"), b"two");
    write(&root.join("Setlists/gig.setlist"), b"gig");
    let song = |title: &str| PackedSong {
        title: title.into(),
        folder: format!("Songs/{title}"),
        needs: Vec::new(),
    };
    let manifest = Manifest {
        name: "Gig".into(),
        setlist: Some("Setlists/gig.setlist".into()),
        songs: vec![song("One"), song("Cafe\u{301}")],
        ..Manifest::default()
    };
    finish(root, manifest).unwrap()
}

/// It as a folder, and as a zip.
fn both(at: &Path) -> [PathBuf; 2] {
    let folder = at.join("Gig");
    made(&folder);
    let zip = at.join("Gig.zip");
    zipped(&folder, &zip).unwrap();
    [folder, zip]
}

#[test]
fn it_reads_back_whole_from_a_folder_and_from_a_zip() {
    let at = tempfile::tempdir().unwrap();
    for made in both(at.path()) {
        let package = Package::at(&made).unwrap();
        assert_eq!(package.manifest.name, "Gig");
        assert_eq!(package.manifest.files.len(), 4);
        assert_eq!(package.manifest.bytes(), (3 << 20) + 9);
        let checked = package.check();
        assert!(checked.is_whole(), "{checked:?}");
    }
    assert_eq!(
        zipped(&at.path().join("Gig"), &at.path().join("Gig.zip")),
        Err(PackageError::AlreadyThere {
            path: at.path().join("Gig.zip").display().to_string()
        })
    );
}

#[test]
fn it_is_brought_in_beside_what_is_there() {
    let at = tempfile::tempdir().unwrap();
    for (n, made) in both(at.path()).iter().enumerate() {
        let library = at.path().join(format!("Library {n}"));
        let (songs, setlists) = (library.join("Songs"), library.join("Setlists"));
        write(&songs.join("Mine/Mine.session"), b"mine");
        let package = Package::at(made).unwrap();
        let brought = package.bring_in(&songs, Some(&setlists)).unwrap();
        assert_eq!(brought.songs.len(), 2);
        assert_eq!(fs::read(songs.join("One/media/1-keys.wav")).unwrap().len(), 3 << 20);
        assert_eq!(fs::read(setlists.join("gig.setlist")).unwrap(), b"gig");
        assert_eq!(fs::read_dir(&songs).unwrap().count(), 3, "nothing left lying about");
        // Once more: nothing here is written over.
        write(&songs.join("One/One.session"), b"changed here");
        let again = package.bring_in(&songs, Some(&setlists)).unwrap();
        assert_eq!((again.songs.len(), again.already.len(), again.setlist), (0, 3, None));
        assert_eq!(fs::read(songs.join("One/One.session")).unwrap(), b"changed here");
        // The set not wanted: said, and nothing written.
        fs::remove_file(setlists.join("gig.setlist")).unwrap();
        let without = package.bring_in(&songs, None).unwrap();
        assert_eq!((without.setlist, without.already.last().unwrap().as_str()), (None, "gig.setlist"));
        assert!(!setlists.join("gig.setlist").exists());
    }
}

#[test]
fn a_file_gone_or_changed_is_named_and_its_song_not_brought_in() {
    let at = tempfile::tempdir().unwrap();
    let folder = at.path().join("Gig");
    made(&folder);
    fs::remove_file(folder.join("Setlists/gig.setlist")).unwrap();
    fs::write(folder.join("Songs/One/media/1-keys.wav"), b"short").unwrap();
    let package = Package::at(&folder).unwrap();
    let checked = package.check();
    assert_eq!(checked.missing, ["Setlists/gig.setlist"]);
    assert_eq!(checked.changed, ["Songs/One/media/1-keys.wav"]);
    let songs = at.path().join("Songs");
    let refused = package.bring_in(&songs, Some(&at.path().join("Setlists")));
    assert!(matches!(refused, Err(PackageError::NotWhole { .. })), "{refused:?}");
    assert!(!songs.join("One").exists());
}

#[test]
fn what_leaves_its_folder_or_is_no_package_is_refused() {
    let at = tempfile::tempdir().unwrap();
    let not_one = |at: &Path| matches!(Package::at(at), Err(PackageError::NotAPackage { .. }));
    assert!(not_one(at.path()));
    write(&at.path().join("notes.zip"), b"not a zip");
    assert!(not_one(&at.path().join("notes.zip")));
    let folder = at.path().join("Gig");
    let mut manifest = made(&folder);
    manifest.files[0].path = "../../out.session".into();
    let list = folder.join(MANIFEST);
    fs::write(&list, serde_json::to_string(&manifest).unwrap()).unwrap();
    assert!(not_one(&folder));
    manifest.files.remove(0);
    manifest.format = FORMAT + 1;
    fs::write(&list, serde_json::to_string(&manifest).unwrap()).unwrap();
    assert!(matches!(Package::at(&list), Err(PackageError::TooNew { .. })));
}

#[test]
fn two_names_differing_by_case_are_refused_on_collect() {
    let at = tempfile::tempdir().unwrap();
    write(&at.path().join("Songs/One/Kick.wav"), b"a");
    write(&at.path().join("Songs/One/kick.wav"), b"b");
    // Where the two are one file there's nothing to refuse.
    if fs::read(at.path().join("Songs/One/Kick.wav")).unwrap() == b"a" {
        let refused = finish(at.path(), Manifest::default());
        assert!(matches!(refused, Err(PackageError::SameName { .. })), "{refused:?}");
    }
}

/// A backup computer's copy of a song: the same wherever it's kept, and
/// another once what's played differs; a take nobody plays makes none.
#[test]
fn a_song_is_the_same_on_two_computers_only_with_what_it_plays_the_same() {
    let root = tempfile::tempdir().unwrap();
    let copy = |computer: &str| {
        let song = root.path().join(computer).join("One");
        write(&song.join("One.session"), b"item source=\"Media/keys.wav\"");
        write(&song.join("Media/keys.wav"), &[7; 300_000]);
        song.join("One.session")
    };
    let (main, backup) = (copy("main"), copy("backup"));
    let same = made_of(&main).unwrap();
    assert_eq!(made_of(&backup).unwrap(), same);
    write(&backup.with_file_name("Media").join("another take.wav"), b"left out");
    write(&backup.with_file_name(".session-history").join("keys.wav"), b"its own");
    assert_eq!(made_of(&backup).unwrap(), same);
    write(&backup.with_file_name("Media").join("keys.wav"), &[7; 299_999]);
    assert_ne!(made_of(&backup).unwrap(), same, "a recording cut short");
    fs::remove_file(main.with_file_name("Media").join("keys.wav")).unwrap();
    assert_ne!(made_of(&main).unwrap(), same, "one that's gone");
}
