use setlist::{
    Availability, Date, Details, Entry, EntryId, ItemKind, Kind, NotHere, Piece, Resolved, Setlist, SetlistId, Setlists, Transition,
};
use song::SongId;

use crate::{Does, Home, MAX_RECENT, Press, Recent, Recents, RowKind, Showing, next_free_name, press, running_order, setlist_cards};

fn entry(id: u64, piece: Piece) -> Entry {
    Entry {
        id: EntryId(id),
        piece,
        notes: String::new(),
        colour: None,
        transition: Transition::Stop,
    }
}

fn set(id: &str, name: &str, kind: Kind, date: Option<(u16, u8, u8)>, songs: usize) -> Setlist {
    Setlist {
        id: SetlistId(id.into()),
        name: name.into(),
        details: Details {
            kind,
            date: date.map(|(year, month, day)| Date { year, month, day }),
            ..Details::default()
        },
        entries: (0..songs)
            .map(|n| entry(n as u64 + 1, Piece::song(SongId(format!("s{n}")), "Song")))
            .collect(),
    }
}

#[test]
fn a_new_project_is_untitled_then_untitled_2_and_on() {
    assert_eq!(next_free_name(None, |_| false), "Untitled");
    assert_eq!(next_free_name(None, |name| name == "Untitled"), "Untitled 2");
    assert_eq!(
        next_free_name(None, |name| ["Untitled", "Untitled 2", "Untitled 3"].contains(&name)),
        "Untitled 4"
    );
    // A gap is filled: "Untitled 2" deleted is the next one again.
    assert_eq!(
        next_free_name(None, |name| ["Untitled", "Untitled 3"].contains(&name)),
        "Untitled 2"
    );
}

#[test]
fn a_new_project_asked_for_by_name_takes_it_or_a_number_after_it() {
    assert_eq!(next_free_name(Some("Sleigh Ride"), |_| false), "Sleigh Ride");
    assert_eq!(next_free_name(Some(" Sleigh Ride "), |name| name == "Sleigh Ride"), "Sleigh Ride 2");
    assert_eq!(next_free_name(Some("  "), |_| false), "Untitled", "a blank name is no name");
}

#[test]
fn a_project_opened_again_moves_to_the_top_once_and_the_oldest_fall_off() {
    let recents = Recents::default().note("/a", "A", 1).note("/b", "B", 2).note("/a", "A", 3);
    let paths: Vec<&str> = recents.list().iter().map(|recent| recent.path.as_str()).collect();
    assert_eq!(paths, ["/a", "/b"]);
    assert_eq!(recents.list()[0].at, 3);
    let many = (0..MAX_RECENT + 5).fold(Recents::default(), |recents, n| recents.note(&format!("/{n}"), "x", n as i64));
    assert_eq!(many.list().len(), MAX_RECENT);
    assert_eq!(many.list()[0].path, format!("/{}", MAX_RECENT + 4));
}

#[test]
fn recents_read_back_what_they_wrote_and_a_broken_file_is_an_empty_list() {
    let recents = Recents::default().note("/songs/Untitled", "Untitled", 7);
    assert_eq!(Recents::parse(&recents.text()), recents);
    assert_eq!(Recents::parse("{ not json"), Recents::default());
    assert_eq!(Recents::parse(""), Recents::default());
}

#[test]
fn a_recent_project_gone_from_the_disk_is_not_offered() {
    let recents = Recents::default().note("/gone", "Gone", 1).note("/here", "Here", 2);
    let left: Vec<String> = recents
        .still_here(|path| path == "/here")
        .list()
        .iter()
        .map(|recent| recent.title.clone())
        .collect();
    assert_eq!(left, ["Here"]);
}

#[test]
fn setlists_with_a_date_come_first_by_date_then_by_name_and_templates_last() {
    let setlists = Setlists::from_parts(
        [
            set("t", "A template", Kind::Template, None, 0),
            set("z", "Zed", Kind::Show, None, 1),
            set("late", "Late", Kind::Service, Some((2026, 12, 20)), 3),
            set("a", "alpha", Kind::Rehearsal, None, 2),
            set("soon", "Soon", Kind::Service, Some((2026, 12, 13)), 5),
        ],
        [],
    );
    let cards = setlist_cards(&setlists);
    let names: Vec<&str> = cards.iter().map(|card| card.name.as_str()).collect();
    assert_eq!(names, ["Soon", "Late", "alpha", "Zed", "A template"]);
    assert_eq!(cards[0].detail, "2026-12-13 · Service");
    assert_eq!(cards[0].songs, 5);
    assert_eq!(cards[2].detail, "Rehearsal");
}

fn resolved() -> Resolved {
    let mut sunday = set("sunday", "Sunday", Kind::Service, Some((2026, 12, 13)), 0);
    sunday.entries = vec![
        entry(1, Piece::Section { name: "Opener".into() }),
        entry(2, Piece::song(SongId("one".into()), "One")),
        entry(
            3,
            Piece::Item {
                item: ItemKind::Prayer,
                title: "Prayer".into(),
                length: None,
            },
        ),
        entry(4, Piece::song(SongId("gone".into()), "Gone")),
    ];
    let here = Availability::Here {
        folder: "/songs/one".into(),
        chart: None,
        length: None,
        key: Some(song_key::Key::minor(9)),
    };
    Resolved {
        setlist: sunday,
        availability: vec![
            Availability::NotASong,
            here,
            Availability::NotASong,
            Availability::NotHere(NotHere::NoSession),
        ],
    }
}

#[test]
fn the_running_order_numbers_songs_and_says_which_are_here() {
    let order = running_order(&resolved());
    assert_eq!(order.name, "Sunday");
    let what: Vec<RowKind> = order.rows.iter().map(|row| row.what.clone()).collect();
    assert_eq!(
        what,
        [
            RowKind::Section,
            RowKind::Song {
                number: 1,
                key: Some("Am".into()),
                here: true
            },
            RowKind::Item,
            RowKind::Song {
                number: 2,
                key: None,
                here: false
            },
        ]
    );
}

fn home() -> Home {
    Home {
        recent: vec![Recent {
            path: "/songs/A".into(),
            title: "A".into(),
            at: 1,
        }],
        setlists: setlist_cards(&Setlists::from_parts([set("sunday", "Sunday", Kind::Service, None, 2)], [])),
        songs_folder: "/songs".into(),
        setlists_folder: "/setlists".into(),
    }
}

#[test]
fn every_press_on_the_start_page() {
    let start = Showing::Start;
    assert_eq!(press(&home(), &start, None, Press::NewProject), Does::NewProject);
    assert_eq!(press(&home(), &start, None, Press::Recent(0)), Does::Open("/songs/A".into()));
    assert_eq!(
        press(&home(), &start, None, Press::Recent(5)),
        Does::Nothing,
        "a row no longer there"
    );
    assert_eq!(
        press(&home(), &start, None, Press::Setlist(0)),
        Does::Show(Showing::Setlist(SetlistId("sunday".into())))
    );
    assert_eq!(press(&home(), &start, None, Press::PlaySet), Does::Nothing);
}

#[test]
fn every_press_on_a_setlists_page() {
    let order = running_order(&resolved());
    let showing = Showing::Setlist(SetlistId("sunday".into()));
    let sunday = || SetlistId("sunday".into());
    assert_eq!(
        press(&home(), &showing, Some(&order), Press::Song(EntryId(2))),
        Does::PlaySetlist {
            setlist: sunday(),
            from: Some(EntryId(2))
        }
    );
    assert_eq!(
        press(&home(), &showing, Some(&order), Press::Song(EntryId(4))),
        Does::Nothing,
        "a song not on this machine doesn't load"
    );
    assert_eq!(
        press(&home(), &showing, Some(&order), Press::Song(EntryId(1))),
        Does::Nothing,
        "a section isn't played"
    );
    assert_eq!(
        press(&home(), &showing, Some(&order), Press::PlaySet),
        Does::PlaySetlist {
            setlist: sunday(),
            from: None
        }
    );
    assert_eq!(press(&home(), &showing, Some(&order), Press::Back), Does::Show(Showing::Start));
    assert_eq!(
        press(&home(), &showing, Some(&order), Press::NewProject),
        Does::NewProject,
        "New project is on every page"
    );
}

#[test]
fn home_with_nothing_says_how_to_start() {
    assert!(Home::default().is_empty());
    assert!(!home().is_empty());
}
