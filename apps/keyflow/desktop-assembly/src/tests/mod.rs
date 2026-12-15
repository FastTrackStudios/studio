//! keyflow-desktop-assembly's tests: the library read from real folders, the
//! Sessions offered, and a join that can't go.

use keyflow_pages::KeyflowHost as _;
use keyflow_pages::model::{JoinCode, Link};

use crate::{Desktop, Folders, LAST_SESSION};

/// A desktop over the made-up library, written into `root`.
fn desktop(root: &std::path::Path) -> Desktop {
    let folders = library_bundle::Folders::in_root(root);
    let store = setlist_files::FolderStore::new(setlist_files::Folders {
        songs: folders.songs.clone(),
        setlists: folders.setlists.clone(),
    });
    library_bundle::give_made_up(&folders, 20_000, &store).expect("the made-up library is written");
    Desktop::new(Folders {
        songs: folders.songs,
        setlists: folders.setlists,
        show_pass: Some(root.join("show-link.pass")),
        home: root.join("keyflow"),
    })
}

#[test]
fn every_song_of_the_set_reads_with_its_chart() {
    let root = tempfile::tempdir().expect("a folder");
    let library = desktop(root.path()).library();
    let set = library.sets.first().expect("the made-up set");
    assert_eq!(set.name, library_bundle::MADE_UP_SET);
    let titles: Vec<_> = set.songs.iter().map(|song| song.title.as_str()).collect();
    assert_eq!(titles, ["Steady Ground", "Paper Boats", "Harbor Lights"]);
    for song in &set.songs {
        let chart = song.charts.first().unwrap_or_else(|| panic!("{} has its chart", song.title));
        assert_eq!(chart.label, "Master Rhythm");
        assert!(!chart.page.sections.is_empty(), "{}'s page has sections", song.title);
    }
}

#[test]
fn this_computers_session_and_the_last_one_joined_are_offered() {
    let root = tempfile::tempdir().expect("a folder");
    let desktop = desktop(root.path());
    assert!(
        desktop.following().offered.is_empty(),
        "no pass here, nothing joined: nothing offered"
    );
    std::fs::write(root.path().join("show-link.pass"), "not-a-real-pass\n").expect("written");
    std::fs::create_dir_all(root.path().join("keyflow")).expect("a folder");
    std::fs::write(root.path().join("keyflow").join(LAST_SESSION), "stage.local:47711 other\n").expect("written");
    let offered = desktop.following().offered;
    let addresses: Vec<_> = offered.iter().map(|offer| offer.code.address.as_str()).collect();
    assert_eq!(addresses, ["127.0.0.1:47711", "stage.local:47711"]);
    assert_eq!(offered[0].code.pass, "not-a-real-pass");
}

#[test]
fn a_join_that_cant_go_says_why_and_leaving_ends_it() {
    let root = tempfile::tempdir().expect("a folder");
    let desktop = desktop(root.path());
    desktop.join(&JoinCode {
        address: "127.0.0.1:1".into(),
        pass: "not a pass".into(),
    });
    let Link::Failed { to, why } = desktop.following().link else {
        panic!("a bad pass fails")
    };
    assert_eq!(to, "127.0.0.1:1");
    assert!(why.contains("pass"), "{why}");
    desktop.leave();
    assert_eq!(desktop.following().link, Link::Off);
}
