use crate::model::{Library, Open, Set, Show, Song};
use crate::screen::{Screen, Tab};

fn library() -> Library {
    let song = |entry, title: &str| Song {
        entry,
        title: title.into(),
        charts: Vec::new(),
    };
    Library {
        sets: vec![Set {
            id: "sunday".into(),
            name: "Sunday".into(),
            when: None,
            songs: vec![song(1, "One"), song(2, "Two"), song(3, "Three")],
        }],
    }
}

fn playing(entry: u64) -> Show {
    Show {
        setlist: Some("sunday".into()),
        entry: Some(entry),
        playing: true,
        ..Show::default()
    }
}

#[test]
fn joining_follows_the_song_the_session_plays() {
    let library = library();
    let screen = Screen::default().joined();
    assert_eq!(screen.tab, Tab::Chart);
    let heard = screen.heard(&library, Some(&playing(2)));
    assert_eq!(heard.open, Some(Open { set: 0, song: 1 }));
    let next = heard.heard(&library, Some(&playing(3)));
    assert_eq!(
        next.open,
        Some(Open { set: 0, song: 2 }),
        "a song change in Session moves the chart"
    );
}

#[test]
fn a_song_picked_by_hand_stops_following_until_follow_is_pressed() {
    let library = library();
    let screen = Screen::default().joined().heard(&library, Some(&playing(2)));
    let picked = screen.opened(Open { set: 0, song: 0 });
    assert!(!picked.following);
    assert_eq!(
        picked.heard(&library, Some(&playing(3))).open,
        Some(Open { set: 0, song: 0 }),
        "not moved while browsing"
    );
    let back = picked.follow(&library, Some(&playing(3)));
    assert_eq!(back.open, Some(Open { set: 0, song: 2 }));
    assert!(back.following);
}

#[test]
fn stepping_moves_through_the_set_by_hand() {
    let library = library();
    let screen = Screen::default().opened(Open { set: 0, song: 0 });
    assert_eq!(screen.stepped(&library, true).open, Some(Open { set: 0, song: 1 }));
    assert_eq!(screen.stepped(&library, false).open, Some(Open { set: 0, song: 0 }));
    assert_eq!(
        Screen::default().stepped(&library, true),
        Screen::default(),
        "nothing open: nothing to step"
    );
}

#[test]
fn a_show_of_a_song_not_here_leaves_the_chart_where_it_is() {
    let library = library();
    let screen = Screen::default().joined().heard(&library, Some(&playing(2)));
    assert_eq!(screen.heard(&library, Some(&playing(99))).open, screen.open);
    assert_eq!(screen.heard(&library, None).open, screen.open);
}
