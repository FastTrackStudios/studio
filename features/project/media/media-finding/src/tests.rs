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
    assert_eq!(choose(WANTED, &places), Some(&places[1]));
}

#[test]
fn agreeing_equally_the_songs_own_is_taken() {
    let places = [
        place("/album/x/Media/12-Kick In.wav", 20, Near::Beside),
        place("/album/me/Media/12-Kick In.wav", 10, Near::Here),
    ];
    assert_eq!(choose(WANTED, &places), Some(&places[1]));
}

/// Two songs' own takes of one name: either would be a guess. The same file
/// twice is no guess.
#[test]
fn two_different_files_that_agree_equally_are_neither() {
    let mut places = [
        place("/album/b/Media/12-Kick In.wav", 20, Near::Beside),
        place("/album/a/Media/12-Kick In.wav", 10, Near::Beside),
    ];
    assert_eq!(choose(WANTED, &places), None);
    places[0].bytes = 10;
    assert_eq!(choose(WANTED, &places), Some(&places[1]), "the first by path, each time the same");
    assert_eq!(choose(WANTED, &[]), None);
}

#[test]
fn what_is_found_and_what_is_not_are_both_said() {
    let finding = find([WANTED, "Media/gone.wav"], |name| {
        if name == "12-kick in.wav" {
            vec![place("/album/set in stone/Media/12-Kick In.wav", 1, Near::Beside)]
        } else {
            vec![]
        }
    });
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
