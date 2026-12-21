//! The walk lists the folders a library has songs and setlists in, and nothing else.

use std::cell::RefCell;

use drive_access::{DocPath, DriveError, Entry, Listing};

use super::walk;

/// A library the shape of a real one: 35 songs each with Media, Backups and Peaks
/// folders (and a group folder of two more), setlists with a People folder, and
/// `libraries` sample-library folders of Studio/Libraries beside them.
fn big_library(folder: &DocPath, libraries: usize, asked: &RefCell<Vec<String>>) -> Result<Listing, DriveError> {
    let entry = |path: String, dir: bool| Entry {
        path: DocPath::new(&path).unwrap(),
        dir,
        size: 0,
        hash: (!dir).then(|| "h".to_owned()),
    };
    asked.borrow_mut().push(folder.as_str().to_owned());
    let at = folder.as_str();
    let entries = match at {
        "Studio/Setlists" => vec![
            entry("Studio/Setlists/Sunday.setlist".into(), false),
            entry("Studio/Setlists/People".into(), true),
        ],
        "Studio/Setlists/People" => vec![entry("Studio/Setlists/People/a.person".into(), false)],
        "Studio/Songs" => (1..=33)
            .map(|n| entry(format!("Studio/Songs/Song {n:02}"), true))
            .chain([entry("Studio/Songs/Album".into(), true)])
            .collect(),
        "Studio/Songs/Album" => ["One", "Two"]
            .iter()
            .map(|song| entry(format!("Studio/Songs/Album/{song}"), true))
            .collect(),
        "Studio/Libraries" => (0..libraries).map(|n| entry(format!("Studio/Libraries/L{n}"), true)).collect(),
        // Song 01 has a light show: its Ignition folder is listed, nothing else of a song's is.
        "Studio/Songs/Song 01/Ignition" => vec![entry("Studio/Songs/Song 01/Ignition/Recital.ignition".into(), false)],
        song if song.starts_with("Studio/Songs/") && song.matches('/').count() <= 3 && !song.ends_with("Album") => {
            let shows = (song == "Studio/Songs/Song 01").then(|| entry(format!("{song}/Ignition"), true));
            ["Media", "Backups", "Peaks"]
                .iter()
                .map(|sub| entry(format!("{song}/{sub}"), true))
                .chain(shows)
                .chain([entry(format!("{song}/{}.session", song.rsplit('/').next().unwrap()), false)])
                .collect()
        }
        _ => panic!("the walk asked for {at}: a song's Media, Backups, Peaks or a library are not its to list"),
    };
    Ok(Listing { entries })
}

#[test]
fn a_real_sized_library_is_listed_by_the_folders_it_has_songs_and_setlists_in() {
    // Studio/Libraries (here 30,000 folders) is never asked for, nor is a song's Media.
    let asked = RefCell::new(Vec::new());
    let list = |folder: DocPath| std::future::ready(big_library(&folder, 30_000, &asked));
    let setlists = pollster::block_on(walk(&list, DocPath::new("Studio/Setlists").unwrap(), false, |_| {})).unwrap();
    let songs = pollster::block_on(walk(&list, DocPath::new("Studio/Songs").unwrap(), true, |_| {})).unwrap();
    assert_eq!(setlists.len(), 2, "the setlist and the person");
    // Every song's own files, and no folder's: 33 songs + Album's two, a session each, and Song 01's show.
    assert_eq!(songs.len(), 36, "{songs:?}");
    assert!(
        songs
            .iter()
            .any(|entry| entry.path.as_str() == "Studio/Songs/Song 01/Ignition/Recital.ignition")
    );
    // Studio/Setlists, its People, Studio/Songs, 33 songs, Album and its two songs, Song 01's Ignition.
    assert_eq!(asked.borrow().len(), 2 + 1 + 33 + 1 + 2 + 1, "{:?}", asked.borrow());
}

#[test]
fn a_tree_that_is_no_folder_of_songs_is_refused_with_its_name_not_listed() {
    let asked = RefCell::new(Vec::new());
    let list = |folder: DocPath| std::future::ready(big_library(&folder, 30_000, &asked));
    let why = pollster::block_on(walk(&list, DocPath::new("Studio/Libraries").unwrap(), false, |_| {}));
    // The first level is 30,000 folders: the walk stops there, before asking for any.
    let Err(DriveError::Unexpected { why }) = why else {
        panic!("{why:?}")
    };
    assert!(why.contains("Studio/Libraries") && why.contains("1500"), "{why}");
    assert_eq!(asked.borrow().len(), 1, "only the root was listed");
}

#[test]
fn a_folder_that_isnt_there_is_empty_and_another_refusal_is_the_walks() {
    let gone = |_: DocPath| std::future::ready(Err::<Listing, _>(DriveError::NotFound { path: "x".into() }));
    assert!(
        pollster::block_on(walk(&gone, DocPath::new("Studio/Songs").unwrap(), true, |_| {}))
            .unwrap()
            .is_empty()
    );
    let down = |_: DocPath| std::future::ready(Err::<Listing, _>(DriveError::Unreachable { why: "down".into() }));
    assert!(matches!(
        pollster::block_on(walk(&down, DocPath::new("Studio/Songs").unwrap(), true, |_| {})),
        Err(DriveError::Unreachable { .. })
    ));
}
