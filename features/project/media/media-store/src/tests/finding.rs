//! An album's folders on a disk, searched for the files of some names.

use std::{collections::HashSet, fs, path::Path};

use media_finding::{Near, Place, choose};

use crate::finding::{CutShort, places, same_contents, within};

fn file(at: &Path, holds: &str) {
    fs::create_dir_all(at.parent().unwrap()).unwrap();
    fs::write(at, holds).unwrap();
}

/// A take of another song of the album, whose folder moved: found in the
/// song beside this one, not in a hidden folder nor by another name.
#[test]
fn a_file_is_found_in_the_song_beside() {
    let album = tempfile::tempdir().unwrap();
    let song = album.path().join("unbreakable");
    file(&song.join("Media/own.wav"), "own");
    file(&album.path().join("set in stone/Media/Kick In.wav"), "kick");
    file(&album.path().join("set in stone/.trash/Kick In.wav"), "no");
    file(&album.path().join("the plague/Media/Kick In 2.wav"), "no");
    let names: HashSet<String> = ["kick in.wav".to_owned(), "own.wav".to_owned()].into();

    let found = places(&song, true, &names).unwrap();
    let kick = &found["kick in.wav"];
    assert_eq!((kick.len(), kick[0].near, kick[0].bytes), (1, Near::Beside, 4));
    assert_eq!(
        found["own.wav"].len(),
        1,
        "its own folder is looked through once: {:?}",
        found["own.wav"]
    );
    let chosen = choose("/gone/set in stone/Media/Kick In.wav", kick, same_contents()).unwrap();
    assert_eq!(Path::new(&chosen.path), album.path().join("set in stone/Media/Kick In.wav"));

    assert!(
        !places(&song, false, &names).unwrap().contains_key("kick in.wav"),
        "only under the folder chosen"
    );
    assert!(places(&album.path().join("nowhere"), false, &names).unwrap().is_empty());
}

#[test]
fn a_search_cut_short_finds_nothing_rather_than_what_it_came_to_first() {
    let song = tempfile::tempdir().unwrap();
    for n in 0..5 {
        file(&song.path().join(format!("{n}/Kick.wav")), "kick");
    }
    let names: HashSet<String> = ["kick.wav".to_owned()].into();
    assert_eq!(within(song.path(), false, &names, 3).unwrap_err(), CutShort);
    assert_eq!(within(song.path(), false, &names, 100).unwrap()["kick.wav"].len(), 5);
}

/// Stems of one length are the same size, whatever they hold.
#[test]
fn files_of_one_size_are_the_same_only_when_they_hold_the_same() {
    let song = tempfile::tempdir().unwrap();
    // Longer than what's read at a time, differing in its last byte.
    let stem = "kick".repeat(100_000);
    let (a, b) = (song.path().join("a/Kick.wav"), song.path().join("b/Kick.wav"));
    file(&a, &stem);
    file(&b, &format!("{}!", &stem[1..]));
    let as_found = |path: &Path| Place {
        path: path.display().to_string(),
        bytes: stem.len() as u64,
        near: Near::Here,
    };
    let last_byte = format!("{}!", &stem[..stem.len() - 1]);
    let (one, other) = (as_found(&a), as_found(&b));
    assert!(!same_contents()(&one, &other));
    file(&b, &last_byte);
    assert!(!same_contents()(&one, &other), "read to the end");
    file(&b, &stem);
    assert!(same_contents()(&one, &other));
    assert!(
        !same_contents()(&one, &as_found(&song.path().join("gone.wav"))),
        "one that doesn't read is not the same"
    );
}
