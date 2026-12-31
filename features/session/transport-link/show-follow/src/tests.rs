use super::*;

#[test]
fn the_song_is_opened_first_then_the_transport_follows() {
    let wanted = Wanted {
        entry: Some(4),
        seconds: 30.0,
        playing: true,
    };
    let here = Here {
        entry: Some(3),
        seconds: 0.0,
        playing: false,
    };
    assert_eq!(
        steer(here, wanted),
        [Step::GoToSong { entry: 4 }],
        "nothing else until the song is open"
    );
    let here = Here { entry: Some(4), ..here };
    assert_eq!(steer(here, wanted), [Step::Seek { seconds: 30.0 }, Step::Play]);
    let playing = Here {
        entry: Some(4),
        seconds: 30.02,
        playing: true,
    };
    assert_eq!(steer(playing, wanted), [], "within the seek threshold: plays on");
    assert_eq!(
        steer(Here { seconds: 30.1, ..playing }, wanted),
        [Step::Seek { seconds: 30.0 }],
        "out: seeks"
    );
    let stopped = Wanted { playing: false, ..wanted };
    assert_eq!(steer(playing, stopped), [Step::Stop, Step::Seek { seconds: 30.0 }]);
    assert_eq!(
        steer(
            Here {
                playing: false,
                seconds: 30.0,
                ..playing
            },
            stopped
        ),
        [],
        "parked there"
    );
    assert_eq!(
        steer(Here { entry: None, ..playing }, Wanted { entry: None, ..wanted }),
        [],
        "no set either side: the transport alone"
    );
}

/// Next pressed twice in song 1 as the link stalls: both say song 1, so the
/// second does nothing in song 2.
#[test]
fn a_press_of_next_says_the_song_it_was_pressed_in() {
    let songs = [4, 9, 2];
    let beside = |from, after, entry| Ask::GoToSong {
        entry,
        beside: Some(Beside { from, after }),
    };
    assert_eq!(Ask::NextSong.pressed_in(Some(4), &songs), beside(4, true, 9));
    assert_eq!(Ask::PreviousSong.pressed_in(Some(2), &songs), beside(2, false, 9));
    // Nothing beside it here: the show's set may have been added to.
    assert_eq!(Ask::NextSong.pressed_in(Some(2), &songs), beside(2, true, 2));
    assert_eq!(Ask::PreviousSong.pressed_in(Some(4), &songs), beside(4, false, 4));
    assert_eq!(Ask::NextSong.pressed_in(None, &songs), Ask::NextSong);
    assert_eq!(
        Ask::NextSong.pressed_in(Some(7), &songs),
        beside(7, true, 7),
        "a song this device lacks"
    );
    assert_eq!(Ask::Play.pressed_in(Some(4), &songs), Ask::Play);
    let seek = |from| Ask::Seek { seconds: 9.0, from };
    assert_eq!(seek(None).pressed_in(Some(4), &songs), seek(Some(4)));
    let before = r#"{"Seek":{"seconds":9.0}}"#;
    assert_eq!(
        serde_json::from_str::<Ask>(before).ok(),
        Some(seek(None)),
        "from a device before it"
    );
}

/// Apps of two versions in one show: each reads the other's song presses.
#[test]
fn a_song_press_is_read_by_a_host_from_before_it_said_where() {
    #[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    enum Old {
        GoToSong { entry: u64 },
    }
    let new = serde_json::to_string(&Ask::NextSong.pressed_in(Some(4), &[4, 9])).unwrap();
    assert_eq!(serde_json::from_str::<Old>(&new).unwrap(), Old::GoToSong { entry: 9 });
    let old = serde_json::to_string(&Old::GoToSong { entry: 9 }).unwrap();
    assert_eq!(serde_json::from_str::<Ask>(&old).unwrap(), Ask::GoToSong { entry: 9, beside: None });
}

/// A song missing on either computer, or another version of it, is unlike;
/// one only here is nobody's business.
#[test]
fn songs_are_the_same_on_two_computers_only_when_made_of_the_same() {
    let files = |songs: &[(u64, Option<&str>)]| SetFiles {
        setlist: "gig".into(),
        songs: songs.iter().map(|(entry, made)| (*entry, made.map(Into::into))).collect(),
    };
    let main = files(&[(1, Some("a")), (2, Some("b")), (3, None), (4, Some("d"))]);
    let here = files(&[(1, Some("a")), (2, Some("other")), (3, None), (9, Some("z"))]);
    assert_eq!(main.unlike(&here), [2, 3, 4]);
    assert_eq!(main.unlike(&main), [3]);
}
