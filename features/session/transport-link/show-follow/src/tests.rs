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
