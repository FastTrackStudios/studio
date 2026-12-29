//! The setlists changed on their pages, in a window over a store in
//! memory, pressed and dragged as a person would.

use std::rc::Rc;

use dioxus::prelude::*;
use headless_window::Headless;
use launcher_model::editing::{self, NewSet, Shelf};
use launcher_model::navigation::{App, Opened, Place, Where};
use launcher_model::{Does, Launcher, RunningOrder};
use setlist::{Date, EntryId, Event, Kind, Recurrence, Setlist, SetlistAction, SetlistId, SetlistStore as _, Transition};
use setlist_fake::MemoryStore;
use song::{Arrangement, LibraryAction, RelativePath, Song, SongId};
use song_key::Key;

use crate::LauncherPage;
use crate::editing::{Change, Editing};

const TODAY: Date = Date {
    year: 2026,
    month: 12,
    day: 24,
};
const PHONE: (u32, u32) = (402, 860);
const TABLET: (u32, u32) = (900, 800);
const LAPTOP: (u32, u32) = (1360, 860);

/// Four made-up songs, a set of three of them in two halves, and a
/// gathering every Sunday.
fn store() -> MemoryStore {
    let store = MemoryStore::new();
    for (title, artist, key) in [
        ("Harbor Lights", "The Pilots", Key::major(7)),
        ("Slow Tide", "The Pilots", Key::minor(9)),
        ("Paper Moon Road", "Ada", Key::major(0)),
        ("Glass Orchard", "Ada", Key::major(4)),
    ] {
        let folder = |name: &str| RelativePath::new(name).expect("a folder");
        let song = Song {
            artist: Some(artist.into()),
            key: Some(key),
            tempo: Some(92.0),
            length: Some(215.0),
            arrangements: if title == "Harbor Lights" {
                vec![Arrangement {
                    name: "Acoustic".into(),
                    session: folder("acoustic"),
                }]
            } else {
                Vec::new()
            },
            ..Song::titled(title)
        };
        store.change_library(LibraryAction::PutSong { song, folder: None }).expect("a song");
    }
    let new = NewSet {
        name: "Evening".into(),
        date: Some(TODAY),
        ..NewSet::default()
    };
    let (id, actions) = editing::make(&store.setlists(), &new).expect("a name");
    assert_eq!(id, evening());
    actions.into_iter().for_each(|action| store.execute(action).expect("made"));
    for song in ["harbor-lights", "slow-tide"] {
        store
            .execute(editing::add_song(&set(&store), &library_song(&store, song)))
            .expect("added");
    }
    store.execute(editing::add_else(&set(&store), None, "Second half")).expect("added");
    store
        .execute(editing::add_song(&set(&store), &library_song(&store, "paper-moon-road")))
        .expect("added");
    let event = Event {
        recurs: Some(Recurrence { days: vec![0], size: 4 }),
        ..Event::named("gathering", "Gathering")
    };
    store.execute(SetlistAction::PutEvent { event }).expect("an event");
    store
}

fn evening() -> SetlistId {
    SetlistId("evening_2026-12-24".into())
}

fn library_song(store: &MemoryStore, id: &str) -> Song {
    store.library().get(&SongId(id.into())).expect("in the library").song.clone()
}

fn set(store: &MemoryStore) -> Setlist {
    store.setlists().get(&evening()).expect("the set").clone()
}

fn shelf(store: &MemoryStore) -> Shelf {
    Shelf {
        setlists: store.setlists(),
        library: store.library(),
    }
}

fn listed(store: &MemoryStore) -> Launcher {
    let setlists = store.setlists();
    let cards = launcher_model::setlist_cards(&setlists);
    Launcher {
        shows: launcher_model::show_cards(&setlists, &cards, |_| None),
        setlists: cards,
        today: Some(TODAY),
        ..Launcher::default()
    }
}

fn order(store: &MemoryStore, id: &SetlistId) -> Option<RunningOrder> {
    Some(launcher_model::running_order(&store.resolve(id.clone()).ok()?, &store.library()))
}

/// The pages as an app has them: a change goes to the store, and what's
/// shown is read again.
#[derive(Clone)]
struct Here {
    store: Rc<MemoryStore>,
    opened: Option<SetlistId>,
    keeps: bool,
    width: f64,
    app: App,
}

#[component]
fn Root() -> Element {
    let here: Here = use_context();
    let store = here.store.clone();
    let mut home = use_signal(|| listed(&store));
    let mut now = use_signal(|| shelf(&store));
    let mut at = use_signal(|| {
        let place = Where::default().show_place(Place::Setlists);
        match here.opened.clone() {
            Some(id) => place.push(Opened::Setlist(id)),
            None => place,
        }
        .within(here.app)
    });
    let mut shown = use_signal(|| here.opened.as_ref().and_then(|id| order(&store, id)));
    let mut go = {
        let store = store.clone();
        move |next: Where| {
            shown.set(match next.top() {
                Some(Opened::Setlist(id)) => order(&store, id),
                _ => None,
            });
            at.set(next);
        }
    };
    let act = {
        let mut go = go.clone();
        use_callback(move |change: Change| {
            for action in change.actions {
                store.execute(action).expect("the store takes what the page sends");
            }
            now.set(shelf(&store));
            home.set(listed(&store));
            let next = at.peek().clone();
            go(match change.then {
                Some(id) => next.push(Opened::Setlist(id)),
                None => next,
            });
        })
    };
    if here.keeps {
        use_context_provider(|| Editing { shelf: now.into(), act });
    }
    let session = use_signal(|| None);
    let song = use_signal(|| None);
    let width = use_signal(|| here.width);
    rsx! {
        div { style: "position:absolute; inset:0;",
            LauncherPage {
                home, at, order: shown, session, song, width,
                page: VNode::empty(),
                on_does: move |does| {
                    if let Does::Go(next) = does {
                        go(next);
                    }
                },
            }
        }
    }
}

struct Person {
    window: Headless,
    store: Rc<MemoryStore>,
    at: f64,
}

impl Person {
    fn on(size: (u32, u32), opened: Option<SetlistId>) -> Person {
        Person::who(size, opened, true)
    }

    fn who(size: (u32, u32), opened: Option<SetlistId>, keeps: bool) -> Person {
        Person::using(App::Studio, store(), size, opened, keeps)
    }

    fn using(app: App, store: MemoryStore, size: (u32, u32), opened: Option<SetlistId>, keeps: bool) -> Person {
        let store = Rc::new(store);
        let here = Here {
            store: store.clone(),
            opened,
            keeps,
            width: f64::from(size.0),
            app,
        };
        let window = Headless::new(VirtualDom::new(Root).with_root_context(here), size, 0.0);
        let mut person = Person { window, store, at: 0.0 };
        person.settle();
        person
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.at += 400.0;
            self.window.settle(self.at);
        }
    }

    fn press(&mut self, selector: &str) {
        let spot = self.window.middle(selector).unwrap_or_else(|| panic!("{selector} is drawn"));
        self.window.down(spot, self.at);
        self.at += 40.0;
        self.window.up(spot, self.at);
        self.settle();
    }

    /// The row of the song `title` on the page over the show, on its words.
    fn press_song(&mut self, title: &str) {
        let tree = self.window.tree();
        let called = |(name, value): &(String, String)| name == "data-home-song" && value == title;
        let row = tree
            .elements
            .iter()
            .rfind(|element| element.attrs.iter().any(called))
            .expect("its row");
        let (x, y, _, height) = row.shown;
        let spot = (x + 110.0, y + height / 2.0);
        self.window.down(spot, self.at);
        self.at += 40.0;
        self.window.up(spot, self.at);
        self.settle();
    }

    /// A picture to look at, when `SETLIST_PICTURES` says where.
    fn shot(&mut self, name: &str) {
        if let Some(folder) = std::env::var_os("SETLIST_PICTURES") {
            let to = std::path::PathBuf::from(folder).join(format!("{name}.png"));
            headless_window::write_png(&to, &self.window.pixels()).expect("written");
        }
    }

    fn typed(&mut self, words: &str) {
        for letter in words.chars() {
            self.window.key(&letter.to_string(), self.at);
        }
        self.settle();
    }

    /// `entry`'s grip taken to the middle of `to`, moved by `past`.
    fn drag(&mut self, entry: u64, to: &str, past: f32) {
        let (x, y) = self.window.middle(&format!("[data-set-grip=\"{entry}\"]")).expect("a grip");
        let (_, end) = self.window.middle(to).unwrap_or_else(|| panic!("{to} is drawn"));
        self.window.down((x, y), self.at);
        self.settle();
        for part in 1..=4_u8 {
            self.at += 16.0;
            self.window
                .move_to((x, y + (end + past - y) * f32::from(part) / 4.0), true, self.at);
        }
        self.settle();
        self.window.up((x, end + past), self.at);
        self.settle();
    }

    fn has(&self, selector: &str) -> bool {
        self.window.find(selector).is_some()
    }

    fn titles(&self) -> Vec<String> {
        set(&self.store).entries.iter().map(|entry| entry.piece.title()).collect()
    }

    fn entry(&self, id: u64) -> setlist::Entry {
        set(&self.store).entry(EntryId(id)).expect("in the set").clone()
    }

    fn played(&self, id: u64) -> editing::Played {
        editing::played(&self.store.library(), &self.entry(id))
    }
}

#[test]
fn a_row_dragged_by_its_grip_goes_where_its_let_go_on_every_screen() {
    for size in [PHONE, TABLET, LAPTOP] {
        let mut person = Person::on(size, Some(evening()));
        person.drag(1, "[data-set-grip=\"4\"]", -20.0);
        assert_eq!(
            person.titles(),
            ["Slow Tide", "Second half", "Harbor Lights", "Paper Moon Road"],
            "{size:?}: into the next half"
        );
        person.drag(3, "[data-set-grip=\"4\"]", 60.0);
        assert_eq!(
            person.titles(),
            ["Slow Tide", "Harbor Lights", "Paper Moon Road", "Second half"],
            "{size:?}: past the last"
        );
        person.drag(4, "[data-set-grip=\"4\"]", 6.0);
        assert_eq!(
            person.titles(),
            ["Slow Tide", "Harbor Lights", "Paper Moon Road", "Second half"],
            "{size:?}: in its place"
        );
        assert!(!person.has("[data-set-end]"), "{size:?}: let go");
    }
}

#[test]
fn songs_are_added_from_the_library_and_a_section_by_its_name() {
    let mut person = Person::on(PHONE, Some(evening()));
    person.press("[data-home-press=add-songs]");
    assert!(person.has("[data-set-add=slow-tide][data-in-set=yes]") && person.has("[data-set-add=glass-orchard][data-in-set=]"));
    person.press("[data-set-field=search]");
    person.typed("orchard");
    assert!(!person.has("[data-set-add=slow-tide]"));
    person.press("[data-set-add=glass-orchard]");
    assert!(person.has("[data-set-add=glass-orchard][data-in-set=yes]"));
    person.press("[data-set-choice=Section]");
    person.press("[data-set-field=else]");
    person.typed("Encore");
    person.press("[data-set-press=add-else]");
    person.press("[data-set-press=done]");
    assert!(!person.has("[data-set-sheet]"));
    assert_eq!(person.titles()[4..], ["Glass Orchard", "Encore"]);
}

#[test]
fn a_key_is_picked_from_the_chip_and_goes_back_to_the_songs_own() {
    let mut person = Person::on(PHONE, Some(evening()));
    assert!(!person.has("[data-key-moved=3]"));
    person.press("[data-set-press=key-1]");
    person.press("[data-set-key=Bb]");
    assert!(!person.has("[data-set-sheet]"), "picked: put away");
    assert_eq!(person.played(1).key.map(editing::key_name).as_deref(), Some("Bb"));
    assert!(person.has("[data-set-press=key-1] [data-key-moved=3]"), "it says how far");
    person.press("[data-set-press=key-1]");
    person.press("[data-set-press=own-key]");
    assert_eq!(person.played(1).key, Some(Key::major(7)));
}

#[test]
fn an_arrangement_is_picked_where_the_song_has_one() {
    let mut person = Person::on(PHONE, Some(evening()));
    assert!(!person.has("[data-set-press=arrangement-2]"), "it has none");
    person.press("[data-set-press=arrangement-1]");
    person.press("[data-set-choice=Acoustic]");
    assert_eq!(person.played(1).arrangement.as_deref(), Some("Acoustic"));
    person.press("[data-set-press=arrangement-1]");
    person.press("[data-set-choice=Normal]");
    assert_eq!(person.played(1).arrangement, None);
}

#[test]
fn notes_typed_are_kept_when_the_sheet_is_put_away_and_a_segue_at_once() {
    let mut person = Person::on(PHONE, Some(evening()));
    person.press("[data-set-edit=\"2\"]");
    person.press("[data-set-choice=Segue]");
    assert_eq!(person.entry(2).transition, Transition::Segue);
    person.press("[data-set-editor] [data-set-field=Notes]");
    person.typed("Low and slow");
    let (x, _) = person.window.middle("[data-set-sheet-out]").expect("the page behind");
    person.window.down((x, 20.0), person.at);
    person.window.up((x, 20.0), person.at + 30.0);
    person.settle();
    assert!(!person.has("[data-set-sheet]"));
    assert_eq!(person.entry(2).notes, "Low and slow");
}

/// A field of the "number" kind has room for no line of text in the app's
/// window: what was typed was kept, but never seen.
#[test]
fn a_songs_tempo_is_seen_as_its_typed_and_kept() {
    let mut person = Person::on(PHONE, Some(evening()));
    person.press("[data-set-edit=\"2\"]");
    person.press("[data-set-editor] [data-set-field=Tempo]");
    let mut shows = |digit: &str| {
        person.window.key("End", person.at);
        for _ in 0..6 {
            person.window.key("Backspace", person.at);
        }
        person.typed(digit);
        person.window.pixels()
    };
    assert!(shows("8") != shows("1"), "the digit typed is drawn");
    shows("96");
    person.window.key("Enter", person.at);
    person.settle();
    assert_eq!(person.played(2).tempo, Some(96.0));
}

#[test]
fn an_entry_moves_and_is_taken_out_from_its_sheet() {
    let mut person = Person::on(PHONE, Some(evening()));
    person.press("[data-set-edit=\"2\"]");
    person.press("[data-set-press=up]");
    assert_eq!(person.titles()[..2], ["Slow Tide", "Harbor Lights"]);
    person.press("[data-set-press=take-out]");
    assert_eq!(person.titles(), ["Harbor Lights", "Second half", "Paper Moon Road"]);
    assert!(!person.has("[data-set-sheet]"));
}

#[test]
fn a_laptop_edits_the_picked_row_beside_the_list_and_a_tablet_in_a_sheet() {
    let mut laptop = Person::on(LAPTOP, Some(evening()));
    laptop.press("[data-set-edit=\"4\"]");
    assert!(laptop.has("[data-set-inspector] [data-set-editor=\"4\"]") && !laptop.has("[data-set-sheet]"));
    laptop.press("[data-set-inspector] [data-set-key=D]");
    assert_eq!(laptop.played(4).key.map(editing::key_name).as_deref(), Some("D"));
    laptop.press("[data-set-inspector] [data-set-press=take-out]");
    assert_eq!(laptop.titles(), ["Harbor Lights", "Slow Tide", "Second half"]);
    assert!(laptop.has("[data-set-inspector=empty]"));
    let mut tablet = Person::on(TABLET, Some(evening()));
    assert!(!tablet.has("[data-set-inspector]"));
    tablet.press("[data-set-edit=\"4\"]");
    assert!(tablet.has("[data-set-sheet] [data-set-editor=\"4\"]"));
}

#[test]
fn a_set_is_renamed_dated_and_copied_and_the_copy_is_up() {
    let mut person = Person::on(PHONE, Some(evening()));
    person.press("[data-set-press=day]");
    person.press("[data-set-field=Title]");
    person.window.key("End", person.at);
    person.typed(" two");
    person.press("[data-set-field=Where]");
    person.typed("Main Hall");
    person.press("[data-set-choice=Show]");
    person.press("[data-set-press=done]");
    let now = set(&person.store);
    assert_eq!(
        (now.name.as_str(), now.details.venue.as_str(), now.details.kind),
        ("Evening two", "Main Hall", Kind::Show)
    );
    person.press("[data-set-press=day]");
    person.press("[data-set-press=duplicate]");
    let copy = SetlistId("evening-two-copy".into());
    assert_eq!(person.store.setlists().get(&copy).map(|set| set.entries.len()), Some(4));
    person.drag(1, "[data-set-grip=\"2\"]", 20.0);
    let moved = person.store.setlists().get(&copy).expect("the copy").entries[0].piece.title();
    assert_eq!(
        (moved.as_str(), person.titles()[0].as_str()),
        ("Slow Tide", "Harbor Lights"),
        "the copy is what's up"
    );
}

/// Ignition is its view alone: its sets sheet is the way to a set's page,
/// and the show stays as it is until a song is pressed.
#[test]
fn ignition_changes_another_set_over_the_show_and_opens_a_song_of_it() {
    for (size, name) in [(PHONE, "phone"), (LAPTOP, "laptop")] {
        let store = store();
        let new = NewSet {
            name: "Morning".into(),
            from: Some(evening()),
            ..NewSet::default()
        };
        let (morning, actions) = editing::make(&store.setlists(), &new).expect("a name");
        actions.into_iter().for_each(|action| store.execute(action).expect("made"));
        let mut person = Person::using(App::Ignition, store, size, Some(evening()), true);
        let songs = |person: &Person| person.store.setlists().get(&morning).expect("the set").songs().count();
        person.press("[data-home-press=sets]");
        person.shot(&format!("ignition-sets-{name}"));
        person.press("[data-home-set-look=morning]");
        assert!(person.has("[data-home-set-over=morning] [data-set-edit=\"1\"]"), "{size:?}");
        person.shot(&format!("ignition-set-{name}"));
        person.press("[data-home-set-over] [data-set-edit=\"1\"]");
        person.press("[data-set-press=take-out]");
        assert_eq!((songs(&person), person.titles().len()), (2, 4), "{size:?}: that set alone");
        assert!(person.has("[data-home-set-open=Evening]"), "{size:?}: the show as it was");
        person.press_song("Slow Tide");
        assert!(!person.has("[data-home-set-over]"));
        assert!(person.has("[data-home-set-open=Morning]"), "{size:?}: its set, on the song");
    }
}

/// The page of a set that isn't in the shelf it's given.
#[component]
fn Looking() -> Element {
    let given = use_context::<Shelf>();
    let shelf = use_signal(|| given);
    let act = use_callback(|_: Change| {});
    use_context_provider(|| Editing { shelf: shelf.into(), act });
    let (home, order) = (use_signal(Launcher::default), use_signal(|| None));
    rsx! {
        crate::pages::set_over::SetOver { id: SetlistId("not-there".into()), home, order, phone: false, on_press: |_| {}, on_close: |()| {} }
    }
}

/// A set looked at before the setlists are read is on its way; one that
/// isn't among them doesn't read.
#[test]
fn a_set_looked_at_is_being_read_until_the_setlists_are() {
    let says = |shelf: Shelf| {
        let mut window = Headless::new(VirtualDom::new(Looking).with_root_context(shelf), LAPTOP, 0.0);
        window.settle(400.0);
        window
            .tree()
            .elements
            .iter()
            .map(|element| element.text.clone())
            .collect::<Vec<_>>()
            .join(" ")
    };
    let (before, after) = (says(Shelf::default()), says(shelf(&store())));
    assert!(before.contains("Reading the setlist"), "{before}");
    assert!(after.contains("This setlist doesn't read"), "{after}");
}

#[test]
fn a_time_reads_as_its_written_and_what_isnt_one_goes_back() {
    let mut person = Person::on(PHONE, Some(evening()));
    person.press("[data-set-press=day]");
    person.press("[data-set-field=Starts]");
    person.typed("7:30 PM");
    person.press("[data-set-field=Where]");
    let starts = |person: &Person| set(&person.store).details.starts.map(|time| (time.hour, time.minute));
    assert_eq!(starts(&person), Some((19, 30)));
    person.press("[data-set-field=Starts]");
    person.window.key("End", person.at);
    person.typed("ish");
    person.press("[data-set-field=Where]");
    assert_eq!(starts(&person), Some((19, 30)));
    // It went back to 19:30: typed on from there.
    person.press("[data-set-field=Starts]");
    person.window.key("End", person.at);
    person.window.key("Backspace", person.at);
    person.typed("5");
    person.press("[data-set-field=Where]");
    assert_eq!(starts(&person), Some((19, 35)));
}

#[test]
fn a_new_set_is_named_made_and_shown() {
    let mut person = Person::on(PHONE, None);
    person.press("[data-home-press=new-set]");
    person.press("[data-set-press=make]");
    assert_eq!(person.store.setlists().setlists().count(), 1, "no name, no set");
    person.press("[data-set-field=Title]");
    person.typed("Friday");
    person.press("[data-set-press=make]");
    assert!(person.store.setlists().get(&SetlistId("friday_2026-12-24".into())).is_some());
    assert!(person.has("[data-set-press=add-songs]"), "it's up, to be filled");
}

#[test]
fn a_recurring_days_set_is_planned_from_its_row() {
    let mut person = Person::on(TABLET, None);
    person.press("[data-home-show=Gathering]");
    person.press("[data-set-plan=2026-12-27]");
    person.press("[data-set-press=make]");
    let made = person
        .store
        .setlists()
        .get(&SetlistId("gathering_2026-12-27".into()))
        .cloned()
        .expect("planned");
    assert_eq!((made.name.as_str(), made.details.size), ("Gathering", 4));
}

#[test]
fn every_setlist_is_found_by_its_name_or_a_song_in_it() {
    let mut person = Person::on(PHONE, None);
    person.press("[data-home-press=every-set]");
    assert!(person.has("[data-home-setlist=Evening]"));
    person.press("[data-set-field=search]");
    person.typed("moon");
    assert!(person.has("[data-home-setlist=Evening]"), "by its song");
    person.typed("x");
    assert!(!person.has("[data-home-setlist]"));
}

#[test]
fn where_nothing_can_be_kept_nothing_offers_to_change_it() {
    let mut person = Person::who(LAPTOP, Some(evening()), false);
    for change in [
        "[data-set-grip]",
        "[data-set-edit]",
        "[data-set-press]",
        "[data-set-inspector]",
        "[data-home-press=add-songs]",
    ] {
        assert!(!person.has(change), "{change}");
    }
    person.press("[data-home-press=back]");
    assert!(person.has("[data-home-press=every-set]") && !person.has("[data-home-press=new-set]"));
}

#[test]
#[ignore = "pictures to look at, written to SETLIST_PICTURES"]
fn pictures() {
    let folder = std::path::PathBuf::from(std::env::var_os("SETLIST_PICTURES").expect("a folder"));
    for (name, size) in [("phone", PHONE), ("laptop", LAPTOP)] {
        let shot = |person: &mut Person, what: &str| {
            let picture = person.window.pixels();
            headless_window::write_png(&folder.join(format!("{name}-{what}.png")), &picture).expect("written");
        };
        let mut person = Person::on(size, None);
        shot(&mut person, "sets");
        person.press("[data-home-press=new-set]");
        shot(&mut person, "new");
        let mut person = Person::on(size, Some(evening()));
        shot(&mut person, "before");
        person.press("[data-set-press=key-1]");
        shot(&mut person, "key");
        person.press("[data-set-key=Bb]");
        shot(&mut person, "set");
        person.press("[data-set-edit=\"2\"]");
        shot(&mut person, "entry");
        let mut person = Person::on(size, Some(evening()));
        let (x, y) = person.window.middle("[data-set-grip=\"1\"]").expect("a grip");
        person.window.down((x, y), person.at);
        person.settle();
        person.window.move_to((x, y + 110.0), true, person.at);
        person.settle();
        shot(&mut person, "drag");
        let mut person = Person::on(size, Some(evening()));
        person.press("[data-home-press=add-songs]");
        shot(&mut person, "add");
        person.press("[data-set-press=done]");
        person.press("[data-set-press=day]");
        shot(&mut person, "details");
    }
}

thread_local! {
    static SIGNED_IN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The pages with nobody signed in: nothing to list, and nothing changed here.
#[component]
fn SignedOut(at: Where, wide: f64) -> Element {
    use_context_provider(|| crate::editing::SignIn(Callback::new(|()| SIGNED_IN.set(SIGNED_IN.get() + 1))));
    let home = use_signal(|| Launcher {
        today: Some(TODAY),
        ..Launcher::default()
    });
    let mut at = use_signal(|| at.clone());
    let (order, session, song, width) = (use_signal(|| None), use_signal(|| None), use_signal(|| None), use_signal(|| wide));
    rsx! {
        div { style: "position:absolute; inset:0;",
            LauncherPage {
                home, at, order, session, song, width,
                page: VNode::empty(),
                on_does: move |does| {
                    if let Does::Go(next) = does {
                        at.set(next);
                    }
                },
            }
        }
    }
}

#[test]
fn signed_out_the_setlists_are_in_their_place_and_say_how_to_keep_them() {
    for app in [App::Session, App::Ignition, App::Signal] {
        for size in [PHONE, LAPTOP] {
            for place in [Place::Home, Place::Setlists] {
                SIGNED_IN.set(0);
                let props = SignedOutProps {
                    at: Where::at(place).within(app),
                    wide: f64::from(size.0),
                };
                let window = Headless::new(VirtualDom::new_with_props(SignedOut, props), size, 0.0);
                let store = Rc::new(MemoryStore::new());
                let mut person = Person { window, store, at: 0.0 };
                person.settle();
                // Its view alone, with no places in front: its list of sets.
                if app == App::Ignition {
                    person.press("[data-home-press=sets]");
                }
                person.shot(&format!("signed-out-{app:?}-{place:?}-{}", size.0));
                person.press("[data-home-press=sign-in]");
                assert_eq!(SIGNED_IN.get(), 1, "{app:?} {place:?} {size:?}");
            }
        }
    }
}
