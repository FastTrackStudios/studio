//! Changing the setlists: what each press sends, on a store in memory.

use setlist::{Date, EntryId, Event, ItemKind, Kind, Piece, Recurrence, Setlist, SetlistAction, SetlistId, SetlistStore as _};
use setlist_fake::MemoryStore;
use song::{Arrangement, LibraryAction, RelativePath, Song, SongId};
use song_key::Key;

use crate::editing::{self, NewSet, Playing, Shelf};
use crate::navigation::{App, Place, Tab, TabSet, Where};
use crate::{Does, Press, press, running_order};

const THURSDAY: Date = Date {
    year: 2026,
    month: 12,
    day: 24,
};

/// Three made-up songs, and a set of two with a section between them.
fn store() -> MemoryStore {
    let store = MemoryStore::new();
    for (title, artist, key) in [
        ("Harbor Lights", "The Pilots", Key::major(7)),
        ("Slow Tide", "The Pilots", Key::minor(9)),
        ("Paper Moon Road", "Ada", Key::major(0)),
    ] {
        let song = Song {
            artist: Some(artist.into()),
            key: Some(key),
            tempo: Some(92.0),
            session: Some(RelativePath::new(title).expect("a folder")),
            arrangements: vec![Arrangement {
                name: "Acoustic".into(),
                session: RelativePath::new("Acoustic").expect("a folder"),
            }],
            ..Song::titled(title)
        };
        store.change_library(LibraryAction::PutSong { song, folder: None }).expect("a song");
    }
    make(&store, &named("Sunday"));
    for action in [
        editing::add_song(&sunday(&store), &song(&store, "harbor-lights")),
        editing::add_else(&sunday(&store), None, "Second half"),
        editing::add_song(&sunday(&store), &song(&store, "slow-tide")),
    ] {
        store.execute(action).expect("added");
    }
    store
}

fn named(name: &str) -> NewSet {
    NewSet {
        name: name.to_owned(),
        ..NewSet::default()
    }
}

fn make(store: &MemoryStore, new: &NewSet) -> SetlistId {
    let (id, actions) = editing::make(&store.setlists(), new).expect("a name");
    for action in actions {
        store.execute(action).expect("made");
    }
    assert!(store.setlists().get(&id).is_some(), "filed as it said");
    id
}

fn shelf(store: &MemoryStore) -> Shelf {
    Shelf {
        setlists: store.setlists(),
        library: store.library(),
    }
}

fn song(store: &MemoryStore, id: &str) -> Song {
    store.library().get(&SongId(id.into())).expect("in the library").song.clone()
}

fn set(store: &MemoryStore, id: &str) -> Setlist {
    store.setlists().get(&SetlistId(id.into())).expect("the set").clone()
}

fn sunday(store: &MemoryStore) -> Setlist {
    set(store, "sunday")
}

fn titles(set: &Setlist) -> Vec<String> {
    set.entries.iter().map(|entry| entry.piece.title()).collect()
}

fn at(entry: u64) -> Playing {
    Playing {
        setlist: SetlistId("sunday".into()),
        entry: EntryId(entry),
    }
}

/// A meeting every Sunday, wanting four songs.
fn sundays(store: &MemoryStore) -> Event {
    let event = Event {
        recurs: Some(Recurrence { days: vec![0], size: 4 }),
        ..Event::named("gathering", "Gathering")
    };
    store.execute(SetlistAction::PutEvent { event: event.clone() }).expect("an event");
    event
}

#[test]
fn next_and_previous_pass_what_isnt_a_song_and_stop_at_the_ends() {
    let shelf = shelf(&store());
    let title = |from, by| editing::step(&shelf, &at(from), by).map(|open| open.title);
    assert_eq!(title(1, 1).as_deref(), Some("Slow Tide"), "over the section");
    assert_eq!(title(3, -1).as_deref(), Some("Harbor Lights"));
    assert_eq!((title(3, 1), title(1, -1), title(1, 0), title(9, 1)), (None, None, None, None));
    assert_eq!(
        (title(2, 1).as_deref(), title(2, -1).as_deref()),
        (Some("Slow Tide"), Some("Harbor Lights"))
    );
}

#[test]
fn a_song_with_no_project_yet_is_stepped_over() {
    let store = store();
    let bare = Song {
        session: None,
        ..song(&store, "slow-tide")
    };
    store
        .change_library(LibraryAction::PutSong { song: bare, folder: None })
        .expect("kept");
    assert_eq!(editing::step(&shelf(&store), &at(1), 1), None);
    assert_eq!(editing::open_entry(&shelf(&store), &at(3)).and_then(|open| open.session), None);
}

#[test]
fn a_song_the_library_doesnt_have_isnt_opened_and_is_stepped_over() {
    let store = store();
    let id = SongId("slow-tide".into());
    store.change_library(LibraryAction::RemoveSong { id }).expect("out");
    assert_eq!(editing::open_entry(&shelf(&store), &at(3)), None);
    assert_eq!(editing::step(&shelf(&store), &at(1), 1), None);
}

#[test]
fn a_key_picked_for_a_set_keeps_the_songs_mode_and_says_how_far_it_moved() {
    let store = store();
    let pick = |entry, root| {
        let action = editing::in_key(&sunday(&store), &store.library(), EntryId(entry), root, None).expect("a key");
        store.execute(action).expect("keyed");
        editing::played(&store.library(), &sunday(&store).entries[entry as usize - 1])
    };
    let minor = pick(3, Some("C"));
    let (key, own) = (minor.key.expect("a key"), minor.own_key.expect("its own"));
    assert_eq!((editing::key_name(key).as_str(), editing::semitones(own, key)), ("Cm", 3));
    let moved = pick(1, Some("F#"));
    assert_eq!(editing::key_name(moved.key.expect("a key")), "F#");
    assert_eq!(editing::semitones(moved.own_key.expect("its own"), moved.key.expect("a key")), -1);
    let back = pick(1, None);
    assert_eq!(back.key, Some(Key::major(7)), "the song's own again");
    assert_eq!(
        editing::in_key(&sunday(&store), &store.library(), EntryId(1), Some("H"), None),
        None
    );
    let open = editing::open_entry(&shelf(&store), &at(3)).expect("a song");
    assert_eq!((open.key, open.playing), (Some(key), Some(at(3))));
}

#[test]
fn a_song_opens_its_own_project_the_arrangements_when_the_set_plays_one() {
    let store = store();
    let session = || {
        let open = editing::open_entry(&shelf(&store), &at(1)).expect("a song");
        open.session.expect("its project").to_string()
    };
    assert!(session().ends_with("/Harbor Lights"), "{}", session());
    let action = SetlistAction::SetEntryArrangement {
        setlist: sunday(&store).id,
        entry: EntryId(1),
        arrangement: Some("Acoustic".into()),
    };
    store.execute(action).expect("arranged");
    assert!(session().ends_with("/Acoustic"), "{}", session());
}

#[test]
fn a_row_dropped_before_another_lands_there_from_above_and_from_below() {
    let store = store();
    let drop = |entry, before: Option<u64>| {
        let action = editing::move_before(&sunday(&store), EntryId(entry), before.map(EntryId))?;
        store.execute(action).expect("moved");
        Some(titles(&sunday(&store)))
    };
    assert_eq!(drop(1, Some(3)).expect("moves"), ["Second half", "Harbor Lights", "Slow Tide"]);
    assert_eq!(drop(3, Some(2)).expect("moves"), ["Slow Tide", "Second half", "Harbor Lights"]);
    assert_eq!(drop(3, None).expect("moves"), ["Second half", "Harbor Lights", "Slow Tide"]);
    assert_eq!(
        (drop(3, None), drop(1, Some(1)), drop(1, Some(3))),
        (None, None, None),
        "where they are"
    );
    let by = |entry, by| editing::move_by(&sunday(&store), EntryId(entry), by);
    assert_eq!((by(2, -1), by(3, 1), by(9, 1)), (None, None, None), "the ends, and no such entry");
    assert!(by(2, 1).is_some());
}

#[test]
fn a_dragged_row_goes_before_the_first_row_whose_middle_is_under_it() {
    let rows = [(EntryId(1), 100.0, 76.0), (EntryId(2), 176.0, 40.0), (EntryId(3), 216.0, 76.0)];
    let before = |y| editing::drop_before(&rows, y).map(|entry| entry.0);
    assert_eq!(
        [
            before(-50.0),
            before(137.0),
            before(139.0),
            before(195.0),
            before(197.0),
            before(400.0)
        ],
        [Some(1), Some(1), Some(2), Some(2), Some(3), None]
    );
}

#[test]
fn a_name_of_only_spaces_makes_and_renames_nothing() {
    let store = store();
    assert_eq!(editing::make(&store.setlists(), &named("  ")), None);
    assert_eq!(editing::rename(&sunday(&store), " "), None);
    assert_eq!(editing::rename(&sunday(&store), "Sunday "), None, "the same name");
    assert_eq!(editing::details(&sunday(&store), |_| {}), None);
}

#[test]
fn what_one_page_changes_of_a_sets_details_leaves_what_another_changed() {
    let store = store();
    // Both looked at it before either changed it.
    let seen = sunday(&store);
    let there = editing::details(&seen, |details| details.date = Some(THURSDAY)).expect("a change");
    let here = editing::details(&seen, |details| details.venue = "Main hall".into()).expect("a change");
    for action in [there, here] {
        store.execute(action).expect("kept");
    }
    let now = sunday(&store).details;
    assert_eq!((now.date, now.venue.as_str()), (Some(THURSDAY), "Main hall"));
}

#[test]
fn a_time_is_read_as_people_write_it() {
    let read = |text| editing::time_text(editing::parse_time(text));
    assert_eq!(
        ["18:30", "6:30 PM", "6 pm", "7:05a.m.", "12am", "12:15pm"].map(read),
        ["18:30", "18:30", "18:00", "7:05", "0:00", "12:15"]
    );
    assert_eq!(["7", "25:00", "13pm", "0am", "soon", ""].map(read), [""; 6]);
}

#[test]
fn a_song_with_no_key_in_the_library_keeps_its_charts_mode() {
    let store = store();
    let bare = Song {
        key: None,
        ..song(&store, "slow-tide")
    };
    store
        .change_library(LibraryAction::PutSong { song: bare, folder: None })
        .expect("kept");
    let key = |shown| {
        let action = editing::in_key(&sunday(&store), &store.library(), EntryId(3), Some("C"), shown);
        store.execute(action.expect("a key")).expect("keyed");
        let key = editing::played(&store.library(), &sunday(&store).entries[2]).key;
        let back = editing::in_key(&sunday(&store), &store.library(), EntryId(3), None, None);
        store.execute(back.expect("its own")).expect("back");
        editing::key_name(key.expect("a key"))
    };
    assert_eq!([key(Some("Am")), key(Some("A")), key(None)], ["Cm", "C", "C"]);
}

#[test]
fn a_meeting_with_an_empty_set_is_that_set_given_last_times_songs() {
    let store = store();
    let event = sundays(&store);
    let new = |from| NewSet {
        date: editing::next_unplanned(&store.setlists(), &event, THURSDAY),
        event: Some(event.id.clone()),
        from,
        ..NewSet::default()
    };
    let first = make(&store, &new(None));
    let (again, nothing) = editing::make(&store.setlists(), &new(None)).expect("the set there");
    assert_eq!((&again, nothing), (&first, Vec::new()));
    let filled = make(&store, &new(Some(sunday(&store).id)));
    assert_eq!((&filled, titles(&set(&store, &filled.0))), (&first, titles(&sunday(&store))));
}

#[test]
fn a_copy_is_named_and_filed_as_nothing_else_is() {
    let store = store();
    for name in ["Sunday copy", "Sunday copy 2"] {
        let (id, actions) = editing::duplicate(&store.setlists(), &sunday(&store));
        for action in actions {
            store.execute(action).expect("copied");
        }
        let copy = set(&store, &id.0);
        assert_eq!((copy.name.as_str(), titles(&copy)), (name, titles(&sunday(&store))));
    }
}

#[test]
fn a_set_with_a_name_of_no_letters_still_gets_an_id() {
    let store = store();
    let ids = [make(&store, &named("主日")), make(&store, &named("主日"))];
    assert_eq!(ids.map(|id| id.0), ["setlist", "setlist-2"]);
    let long = make(
        &store,
        &NewSet {
            date: Some(THURSDAY),
            ..named(&"long ".repeat(40))
        },
    );
    assert!(song::is_id(&long.0), "{long}");
}

#[test]
fn a_template_has_no_day_and_a_set_started_from_it_has_its_songs() {
    let store = store();
    let (template, actions) = editing::template(&store.setlists(), &sunday(&store)).expect("a template");
    for action in actions {
        store.execute(action).expect("kept");
    }
    let kept = set(&store, &template.0);
    assert_eq!((kept.details.kind, kept.details.date), (Kind::Template, None));
    let friday = make(
        &store,
        &NewSet {
            date: Some(THURSDAY),
            from: Some(template),
            ..named("Friday")
        },
    );
    let friday = set(&store, &friday.0);
    assert_eq!((friday.details.kind, friday.details.date), (Kind::Service, Some(THURSDAY)));
    assert_eq!(titles(&friday), titles(&sunday(&store)));
}

#[test]
fn a_meeting_is_planned_on_its_next_free_day_from_last_time() {
    let store = store();
    let event = sundays(&store);
    let plan = |today, from: Option<SetlistId>| {
        let date = editing::next_unplanned(&store.setlists(), &event, today).expect("a day");
        let id = make(
            &store,
            &NewSet {
                date: Some(date),
                event: Some(event.id.clone()),
                from,
                ..NewSet::default()
            },
        );
        (date, id)
    };
    let (first, planned) = plan(THURSDAY, None);
    assert_eq!((first.day, planned.0.as_str()), (27, "gathering_2026-12-27"));
    // Nothing in it yet: still the day to plan.
    assert_eq!(editing::next_unplanned(&store.setlists(), &event, THURSDAY), Some(first));
    store
        .execute(editing::add_song(&set(&store, &planned.0), &song(&store, "slow-tide")))
        .expect("added");
    let next = editing::next_unplanned(&store.setlists(), &event, THURSDAY).expect("a day");
    let last = editing::last_time(&store.setlists(), &event.id, next)
        .expect("last time's")
        .id
        .clone();
    assert_eq!(last, planned);
    assert_eq!(editing::last_time(&store.setlists(), &event.id, first), None);
    let (second, copied) = plan(THURSDAY, Some(last));
    assert_eq!((second.month, second.day), (1, 3));
    let copied = set(&store, &copied.0);
    assert_eq!((copied.name.as_str(), titles(&copied)), ("Gathering", vec!["Slow Tide".to_owned()]));
}

#[test]
fn songs_are_found_by_title_or_artist_and_sets_by_their_songs() {
    let store = store();
    let library = store.library();
    let found = |query, few| -> Vec<String> {
        editing::search(&library, query, few, 30)
            .iter()
            .map(|placed| placed.song.title.clone())
            .collect()
    };
    assert_eq!(found("PILOT", 8), ["Harbor Lights", "Slow Tide"]);
    assert_eq!(found(" moon", 8), ["Paper Moon Road"]);
    assert_eq!(found("", 2), ["Harbor Lights", "Paper Moon Road"]);
    let sunday = sunday(&store);
    assert!(editing::finds(&sunday, "slow") && editing::finds(&sunday, "SUN") && !editing::finds(&sunday, "moon"));
    assert_eq!(editing::times_in(&sunday, &SongId("slow-tide".into())), 1);
}

#[test]
fn an_item_with_no_name_is_named_by_its_kind() {
    let set = sunday(&store());
    let title = |kind, name| match editing::add_else(&set, kind, name) {
        SetlistAction::AddEntry { piece, .. } => piece,
        other => panic!("{other:?}"),
    };
    assert_eq!(title(None, " "), Piece::Section { name: "Section".into() });
    assert_eq!(title(Some(ItemKind::Reading), "").title(), "Reading");
    assert_eq!(title(Some(ItemKind::Video), "Welcome").title(), "Welcome");
}

#[test]
fn what_a_field_holds_reads_back_and_nonsense_reads_as_nothing() {
    assert_eq!(editing::parse_date(&editing::date_text(Some(THURSDAY))), Some(THURSDAY));
    assert_eq!((editing::parse_date("2026-02-30"), editing::parse_date("tomorrow")), (None, None));
    assert_eq!(editing::parse_time("9:05").map(|time| (time.hour, time.minute)), Some((9, 5)));
    assert_eq!((editing::parse_time("25:00"), editing::parse_time("")), (None, None));
}

#[test]
fn a_change_refused_leaves_the_shelf_as_it_was() {
    let shelf = shelf(&store());
    let sunday = SetlistId("sunday".into());
    let gone = SetlistAction::RemoveEntry {
        setlist: sunday.clone(),
        entry: EntryId(9),
    };
    let renamed = SetlistAction::RenameSetlist {
        setlist: sunday.clone(),
        name: "Monday".into(),
    };
    assert!(shelf.after(&[renamed.clone(), gone]).is_err());
    let after = shelf.after(&[renamed]).expect("renamed");
    assert_eq!(after.setlists.get(&sunday).map(|set| set.name.as_str()), Some("Monday"));
}

#[test]
fn keyflow_shows_the_setlists_and_opens_a_song_of_one_in_its_own_window() {
    let store = store();
    let shelf = shelf(&store);
    let home = editing::listed(&shelf, "/songs", THURSDAY);
    let at = Where::at(Place::LightShows).within(App::Keyflow);
    assert_eq!((at.place, App::Keyflow.places()), (Place::Setlists, &[Place::Setlists][..]));
    let Does::Go(set) = press(&home, &at, None, Press::Setlist(0)) else {
        panic!("a set opens")
    };
    assert_eq!(
        (set.tab(), App::Keyflow.tabs(TabSet::Overview)),
        (Some(Tab::Overview), &[Tab::Overview][..])
    );
    let order = running_order(&store.resolve(sunday(&store).id).expect("it resolves"), &store.library());
    let opens = |entry| Does::OpenSong {
        setlist: sunday(&store).id,
        entry: EntryId(entry),
    };
    let pressed = |what| press(&home, &set, Some(&order), what);
    assert_eq!(pressed(Press::Song(EntryId(3))), opens(3));
    assert_eq!(pressed(Press::OpenSet), opens(1), "from its first song");
}

#[test]
fn a_set_made_is_listed_beside_the_others_and_they_keep_their_art() {
    let store = store();
    let mut was = editing::listed(&shelf(&store), "/songs", THURSDAY);
    let first = was.setlists[0].id.clone();
    was.setlists[0].art = Some("art".to_owned());
    let made = make(&store, &named("Gathering"));
    let now = editing::relisted(was.clone(), &shelf(&store), None);
    let art = |id: &SetlistId| now.setlists.iter().find(|card| card.id == *id).map(|card| card.art.clone());
    assert_eq!(art(&made), Some(None));
    assert_eq!(art(&first), Some(Some("art".to_owned())));
    assert_eq!(now.songs_folder, was.songs_folder);
}
