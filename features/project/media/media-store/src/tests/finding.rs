//! An album's folders on a disk, searched for the files of some names.

use std::{collections::HashSet, fs, path::Path};

use media_finding::{Near, choose};

use crate::finding::{CutShort, places, within};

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
    let chosen = choose("/gone/set in stone/Media/Kick In.wav", kick).unwrap();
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
