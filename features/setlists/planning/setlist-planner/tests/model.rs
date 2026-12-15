//! Every press of the planning pages, as the action it sends (or none).

use setlist::{Date, Details, Entry, EntryId, Piece, Setlist, SetlistAction, SetlistId, Setlists, Transition};
use setlist_planner::model::{self, OpenIn, RowKind};
use song::{Library, Placed, RelativePath, Song, SongId};
use song_key::Key;

fn placed(id: &str, title: &str, key: Option<Key>) -> Placed {
    let mut song = Song::titled(title);
    song.id = SongId(id.into());
    song.key = key;
    song.artist = Some("The Band".into());
    Placed {
        folder: RelativePath::new(title).unwrap(),
        song,
    }
}

fn library() -> Library {
    Library::from_songs([
        placed("know-me", "Know Me", Some(Key::minor(4))),
        placed("drive", "Drive To LA", Some(Key::major(2))),
    ])
}

fn entry(id: u64, piece: Piece) -> Entry {
    Entry {
        id: EntryId(id),
        piece,
        notes: String::new(),
        colour: None,
        transition: Transition::Stop,
    }
}

fn set() -> Setlist {
    Setlist {
        id: SetlistId("sunday_2026-12-20".into()),
        name: "Sunday".into(),
        details: Details {
            date: Some(Date {
                year: 2026,
                month: 12,
                day: 20,
            }),
            ..Details::default()
        },
        entries: vec![
            entry(1, Piece::Section { name: "Top".into() }),
            entry(2, Piece::song(SongId("know-me".into()), "Know Me")),
            entry(3, Piece::song(SongId("drive".into()), "Drive To LA")),
            entry(4, Piece::song(SongId("gone".into()), "Not Here")),
        ],
    }
}

#[test]
fn rows_number_songs_and_read_their_keys_from_the_library() {
    let rows = model::rows(&set(), &library(), &Setlists::default());
    assert_eq!(rows[0].what, RowKind::Section);
    assert_eq!(rows[0].number, None);
    assert_eq!((rows[1].number, rows[1].key.as_str(), rows[1].here), (Some(1), "Em", true));
    assert_eq!((rows[2].number, rows[2].key.as_str()), (Some(2), "D"));
    assert!(!rows[3].here, "a song not in the library is said so");
    assert_eq!(rows[3].title, "Not Here");
}

#[test]
fn a_keys_change_shows_the_songs_own() {
    let mut setlist = set();
    if let Piece::Song { key, .. } = &mut setlist.entries[1].piece {
        *key = Some(Key::minor(9));
    }
    let rows = model::rows(&setlist, &library(), &Setlists::default());
    assert_eq!(rows[1].key, "Am");
    assert_eq!(rows[1].from_key.as_deref(), Some("Em"));
}

#[test]
fn keys_parse_as_musicians_write_them() {
    assert_eq!(model::parse_key("").unwrap(), None);
    assert_eq!(
        model::parse_key("D").unwrap(),
        Some(Key {
            root: 2,
            minor: false,
            sharps: false
        })
    );
    assert_eq!(
        model::parse_key("F#m").unwrap(),
        Some(Key {
            root: 6,
            minor: true,
            sharps: true
        })
    );
    assert_eq!(
        model::parse_key("bbmin").unwrap(),
        Some(Key {
            root: 10,
            minor: true,
            sharps: false
        })
    );
    assert_eq!(
        model::parse_key(" Eb ").unwrap(),
        Some(Key {
            root: 3,
            minor: false,
            sharps: false
        })
    );
    assert!(model::parse_key("H").is_err());
    assert!(model::parse_key("Dx").is_err());
    assert_eq!(
        model::key_name(Key {
            root: 6,
            minor: true,
            sharps: true
        }),
        "F#m"
    );
}

#[test]
fn setting_a_key_sends_it_and_the_same_key_sends_nothing() {
    let setlist = set();
    let sent = model::set_key(&setlist, EntryId(2), "A").unwrap();
    assert_eq!(
        sent,
        Some(SetlistAction::SetEntryKey {
            setlist: setlist.id.clone(),
            entry: EntryId(2),
            key: Some(Key::major(9))
        })
    );
    assert_eq!(model::set_key(&setlist, EntryId(2), "").unwrap(), None, "no key set and none typed");
    assert!(model::set_key(&setlist, EntryId(2), "nope").is_err());
}

#[test]
fn moving_stops_at_either_end() {
    let setlist = set();
    assert_eq!(model::move_by(&setlist, EntryId(1), -1), None);
    assert_eq!(model::move_by(&setlist, EntryId(4), 1), None);
    assert_eq!(
        model::move_by(&setlist, EntryId(3), -1),
        Some(SetlistAction::MoveEntry {
            setlist: setlist.id.clone(),
            entry: EntryId(3),
            to: 1
        })
    );
}

#[test]
fn adding_a_song_puts_it_at_the_end() {
    let setlist = set();
    let lib = library();
    let action = model::add_song(&setlist, lib.get(&SongId("drive".into())).unwrap());
    assert_eq!(
        action,
        SetlistAction::AddEntry {
            setlist: setlist.id.clone(),
            piece: Piece::song(SongId("drive".into()), "Drive To LA"),
            at: None
        }
    );
}

#[test]
fn segue_toggles_and_notes_send_only_a_change() {
    let setlist = set();
    assert_eq!(
        model::toggle_segue(&setlist, EntryId(2)),
        Some(SetlistAction::SetEntryTransition {
            setlist: setlist.id.clone(),
            entry: EntryId(2),
            transition: Transition::Segue
        })
    );
    assert_eq!(model::set_notes(&setlist, EntryId(2), ""), None);
    assert!(model::set_notes(&setlist, EntryId(2), "Capo 2").is_some());
}

#[test]
fn search_finds_by_title_or_artist_in_title_order() {
    let lib = library();
    let titles = |q: &str| model::search(&lib, q).into_iter().map(|p| p.song.title.clone()).collect::<Vec<_>>();
    assert_eq!(titles(""), ["Drive To LA", "Know Me"]);
    assert_eq!(titles("know"), ["Know Me"]);
    assert_eq!(titles("the band").len(), 2);
    assert!(titles("zzz").is_empty());
}

#[test]
fn a_new_set_gets_a_free_dated_slug() {
    let date = Some(Date {
        year: 2026,
        month: 12,
        day: 20,
    });
    assert_eq!(model::new_id("Sunday Morning!", date, |_| false).0, "sunday-morning_2026-12-20");
    assert_eq!(model::new_id("  ", None, |_| false).0, "setlist");
    let taken = |id: &SetlistId| id.0 == "gig";
    assert_eq!(model::new_id("Gig", None, taken).0, "gig-2");
    let SetlistAction::CreateSetlist { id, name, details } = model::create(&Setlists::default(), " Gig ", date, model::parse_time("18:30"))
    else {
        panic!("a create")
    };
    assert_eq!((id.0.as_str(), name.as_str()), ("gig_2026-12-20", "Gig"));
    assert_eq!(details.starts.map(|t| (t.hour, t.minute)), Some((18, 30)));
}

#[test]
fn dates_and_times_are_refused_when_they_arent_real() {
    assert_eq!(
        model::parse_date("2026-12-20"),
        Some(Date {
            year: 2026,
            month: 12,
            day: 20
        })
    );
    assert_eq!(model::parse_date("2026-02-30"), None);
    assert_eq!(model::parse_date(""), None);
    assert!(model::parse_time("24:00").is_none());
}

#[test]
fn home_lists_coming_sets_soonest_first_and_past_ones_latest_first() {
    let at = |id: &str, day: u8| Setlist {
        id: SetlistId(id.into()),
        name: id.into(),
        details: Details {
            date: Some(Date {
                year: 2026,
                month: 12,
                day,
            }),
            ..Details::default()
        },
        entries: Vec::new(),
    };
    let setlists = Setlists::from_parts([at("a", 10), at("b", 25), at("c", 18), at("d", 2)], []);
    let (coming, past) = model::cards(
        &setlists,
        Date {
            year: 2026,
            month: 12,
            day: 15,
        },
    );
    assert_eq!(coming.iter().map(|c| c.id.0.as_str()).collect::<Vec<_>>(), ["c", "b"]);
    assert_eq!(past.iter().map(|c| c.id.0.as_str()).collect::<Vec<_>>(), ["a", "d"]);
}

#[test]
fn a_second_guitar_numbers_both() {
    let lineup = model::add_position(&setlist::Lineup::default(), "guitar", "jo");
    let lineup = model::add_position(&lineup, "guitar", "lee");
    let lineup = model::add_position(&lineup, "bass", "sam");
    let names: Vec<String> = lineup.positions.iter().map(setlist::Position::name).collect();
    assert_eq!(names, ["Guitar 1", "Guitar 2", "Bass"]);
    let fewer = model::remove_position(&lineup, 0);
    assert_eq!(fewer.positions.len(), 2);
    assert_eq!(model::remove_position(&fewer, 9), fewer, "a place past the end changes nothing");
}

#[test]
fn a_lineup_is_sent_only_when_it_changed() {
    let setlist = set();
    assert_eq!(model::set_lineup(&setlist, setlist::Lineup::default()), None);
    assert!(model::set_lineup(&setlist, model::add_position(&setlist::Lineup::default(), "keys", "gus")).is_some());
}

#[test]
fn a_person_is_keyed_by_their_name_and_never_takes_anothers_key() {
    let SetlistAction::PutPerson { person } = model::add_person(&Setlists::default(), "Amy North", &["vocals"]).unwrap() else {
        panic!()
    };
    assert_eq!((person.key.0.as_str(), person.name.as_str()), ("amy-north", "Amy North"));
    let setlists = Setlists::default().with_people([person], []);
    let SetlistAction::PutPerson { person } = model::add_person(&setlists, "Amy North", &[]).unwrap() else {
        panic!()
    };
    assert_eq!(person.key.0, "amy-north-2");
    assert!(model::add_person(&setlists, "  ", &[]).is_none());
}

#[test]
fn open_in_names_the_apps_own_domain_and_route() {
    let id = SetlistId("sunday_2026-12-20".into());
    assert_eq!(
        model::open_in(OpenIn::Session, "fasttrackstudio.app", None, &id, None),
        "https://session.fasttrackstudio.app/setlists/sunday_2026-12-20"
    );
    assert_eq!(
        model::open_in(OpenIn::Ignition, "fasttrackstudio.app", Some("my org"), &id, Some(3)),
        "https://ignition.fasttrackstudio.app/setlists/sunday_2026-12-20?org=my%20org&song=3"
    );
}
