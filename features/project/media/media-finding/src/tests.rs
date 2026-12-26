//! Which file of a name is the one, and when none is.

use super::*;
use alloc::{borrow::ToOwned, vec};

fn place(path: &str, bytes: u64, near: Near) -> Place {
    Place {
        path: path.to_owned(),
        bytes,
        near,
    }
}

/// What two files hold isn't asked where it settles nothing.
fn unread(one: &Place, other: &Place) -> bool {
    panic!("{one:?} and {other:?} read for nothing")
}

const WANTED: &str = "/old/disk/album-2026-10-08/set in stone/Media/12-Kick In.wav";

#[test]
fn a_name_is_the_same_whichever_system_wrote_the_path() {
    assert_eq!(name_of("/a/b/Kick.WAV"), "kick.wav");
    assert_eq!(name_of("C:\\Songs\\Media\\Kick.wav"), "kick.wav");
    assert_eq!(name_of("Kick.wav"), "kick.wav");
    assert_eq!(name_of(""), "");
}

/// The song the path names wins over the one that's asking, though a file
/// of that name is in its own folder too.
#[test]
fn the_folder_the_song_named_wins_over_the_nearest() {
    let places = [
        place("/album/unbreakable/Media/12-Kick In.wav", 10, Near::Here),
        place("/album/set in stone/Media/12-Kick In.wav", 20, Near::Beside),
        place("/album/the plague/Media/12-Kick In.wav", 30, Near::Beside),
    ];
    assert_eq!(choose(WANTED, &places, unread), Some(&places[1]));
}

#[test]
fn agreeing_equally_the_songs_own_is_taken() {
    let places = [
        place("/album/x/Media/12-Kick In.wav", 20, Near::Beside),
        place("/album/me/Media/12-Kick In.wav", 10, Near::Here),
    ];
    assert_eq!(choose(WANTED, &places, unread), Some(&places[1]));
}

/// Two takes of one name: either would be a guess. The same file
/// twice is no guess.
#[test]
fn two_different_files_that_agree_equally_are_neither() {
    let mut places = [
        place("/album/me/b/12-Kick In.wav", 20, Near::Here),
        place("/album/me/a/12-Kick In.wav", 10, Near::Here),
    ];
    assert_eq!(choose(WANTED, &places, unread), None, "of two sizes: neither is read");
    places[0].bytes = 10;
    assert_eq!(choose(WANTED, &places, |_, _| false), None, "stems of one length are one size");
    assert_eq!(
        choose(WANTED, &places, |_, _| true),
        Some(&places[1]),
        "the first by path, each time the same"
    );
    assert_eq!(choose(WANTED, &[], unread), None);
}

#[test]
fn what_is_found_and_what_is_not_are_both_said() {
    let finding = find(
        [WANTED, "Media/gone.wav"],
        |name| {
            if name == "12-kick in.wav" {
                vec![place("/album/set in stone/Media/12-Kick In.wav", 1, Near::Beside)]
            } else {
                vec![]
            }
        },
        unread,
        |_| false,
    );
    assert_eq!(
        finding.found,
        [Found {
            from: WANTED.to_owned(),
            to: "/album/set in stone/Media/12-Kick In.wav".to_owned()
        }]
    );
    assert_eq!(finding.missing, ["Media/gone.wav"]);
    assert!(!finding.is_empty() && Finding::default().is_empty());
}

#[test]
fn what_was_found_and_undone_is_missing_again() {
    let finding = Finding {
        found: ["/a/1.wav", "/a/2.wav"]
            .map(|from| Found {
                from: from.into(),
                to: from.replace("/a", "/b"),
            })
            .into(),
        missing: ["/a/3.wav".into()].into(),
    };
    assert_eq!(finding.standing(["/b/1.wav", "/b/2.wav", "/a/3.wav"]), finding);
    let undone = finding.standing(["/a/1.wav", "/b/2.wav", "/a/3.wav"]);
    assert_eq!(undone.found, finding.found[1..]);
    assert_eq!(undone.missing, ["/a/1.wav", "/a/3.wav"]);
}

/// Every song has a `Media/12-Kick In.wav`: another song's is never played
/// for this one's, though it's the only one there is.
#[test]
fn another_songs_file_of_the_name_is_not_it() {
    let beside = [place("/album/the plague/Media/12-Kick In.wav", 30, Near::Beside)];
    assert_eq!(choose(WANTED, &beside, unread), None, "another song, by its folder");
    assert_eq!(choose("Media/12-Kick In.wav", &beside, unread), None, "this song's own, gone");
    let here = [place("/chosen/12-Kick In.wav", 30, Near::Here)];
    assert_eq!(choose(WANTED, &here, unread), Some(&here[0]), "in the folder a person chose, it is");
}

#[test]
fn one_file_is_not_found_for_two_nor_for_one_when_another_plays_it() {
    let (one, two) = ("/old/Take 1/Kick.wav", "/old/Take 2/Kick.wav");
    let here = |_: &str| vec![place("/album/me/Media/Kick.wav", 1, Near::Here)];
    let finding = find([one, two], here, unread, |_| false);
    assert_eq!(
        (finding.found.len(), finding.missing),
        (0, vec![one.to_owned(), two.to_owned()]),
        "two takes, one file: neither"
    );
    assert_eq!(find([one], here, unread, |_| false).found.len(), 1);
    assert_eq!(
        find([one], here, unread, |to| to == "/album/me/Media/Kick.wav").missing,
        [one],
        "the song's own kick already"
    );
    // Two ways to one file, both naming its folder, are both it.
    let (mac, linux) = ("/Volumes/x/me/Media/Kick.wav", "/mnt/x/me/Media/Kick.wav");
    assert_eq!(find([mac, linux], here, unread, |_| true).found.len(), 2);
}
