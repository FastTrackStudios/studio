//! The setlists in Keyflow's window: Studio's pages pressed with no screen,
//! over a store in memory of made-up songs.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use headless_window::Headless;
use launcher_model::Launcher;
use launcher_model::editing::{self, NewSet, Shelf};
use launcher_model::navigation::{Opened, Place, Where};
use launcher_view::editing::Change;
use setlist::{Date, SetlistAction, SetlistId, SetlistStore as _, Transition};
use setlist_fake::MemoryStore;
use song::{LibraryAction, RelativePath, Song};

use crate::playback::{Heard, Playback, Player};
use crate::setlists::{AccountSets, Projects, Setlists, start};
use crate::state::{Entry, Keyflow};
use crate::supply::Supply;
use crate::window::KeyflowWindow;

const LAPTOP: (u32, u32) = (1280, 800);
const PHONE: (u32, u32) = (390, 844);
const TODAY: Date = Date {
    year: 2026,
    month: 12,
    day: 24,
};

thread_local! {
    /// The player's playhead, moved by the test; and each song it was told to play, by where that ends, and from where.
    static PLAYHEAD: Cell<Option<f64>> = const { Cell::new(None) };
    static HEARS: Cell<f64> = const { Cell::new(0.0) };
    static PLAYED: std::cell::RefCell<Vec<(f64, f64)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Songs are read before they open, each when the test says ([`Person::read`]).
    static SLOW: Cell<bool> = const { Cell::new(false) };
    static READING: std::cell::RefCell<Vec<futures_channel::oneshot::Sender<bool>>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The chart asked to be put in a set, and which.
    static ADDED: Cell<Option<(SetlistId, String)>> = const { Cell::new(None) };
    /// Someone is signed in: their setlists are beside the device's.
    static ACCOUNT: Cell<bool> = const { Cell::new(false) };
    static OPENED: Cell<Option<Keyflow>> = const { Cell::new(None) };
}

/// Two songs with a section between them, then one with no project.
fn store(set: &str) -> MemoryStore {
    let store = MemoryStore::new();
    for (title, project) in [("Harbor", true), ("Tide", true), ("Paper", false)] {
        let song = Song {
            artist: Some("The Pilots".into()),
            session: project.then(|| RelativePath::new(title).unwrap()),
            ..Song::titled(title)
        };
        store.change_library(LibraryAction::PutSong { song, folder: None }).unwrap();
    }
    let new = NewSet {
        name: set.into(),
        ..NewSet::default()
    };
    let (set, actions) = editing::make(&store.setlists(), &new).unwrap();
    for action in actions {
        store.execute(action).unwrap();
    }
    let songs: Vec<Song> = store.library().songs().map(|placed| placed.song.clone()).collect();
    let song = |title: &str| songs.iter().find(|song| song.title == title).unwrap();
    let here = || store.setlists().get(&set).unwrap().clone();
    for action in [
        editing::add_song(&here(), song("Harbor")),
        editing::add_else(&here(), None, "Second half"),
        editing::add_song(&here(), song("Tide")),
        editing::add_song(&here(), song("Paper")),
    ] {
        store.execute(action).unwrap();
    }
    store
}

fn shelf_of(store: &MemoryStore) -> Shelf {
    Shelf {
        setlists: store.setlists(),
        library: store.library(),
    }
}

/// A song's project in `songs`, its chart called by the song's name.
fn project_in(songs: &str, open: &editing::Open) -> Result<Entry, String> {
    let session = open.session.as_ref().ok_or_else(|| format!("{} has no project yet", open.title))?;
    Ok(Entry {
        title: open.title.clone(),
        from: format!("{songs}/{session}/{}.session", open.title),
        text: format!("{}\n#C 120bpm 4/4\n\nVS 4\nC | Am | F | G\n", open.title),
        song: None,
        snippet: false,
        unread: SLOW.get(),
    })
}

fn slowly(entry: &Entry) -> crate::supply::Reading {
    let (tell, told) = futures_channel::oneshot::channel();
    READING.with_borrow_mut(|reading| reading.push(tell));
    let entry = Entry {
        unread: false,
        ..entry.clone()
    };
    Box::pin(async move {
        match told.await {
            Ok(true) => Ok(entry),
            _ => Err("the disk is out".to_owned()),
        }
    })
}

/// A chart in a file of its own.
fn loose(title: &str, kind: &str) -> Entry {
    Entry {
        title: title.to_owned(),
        from: format!("/charts/{title}{kind}"),
        text: format!("{title}\n#C 120bpm 4/4\n\nVS 4\nC | Am | F | G\n"),
        song: None,
        snippet: kind != ".kf",
        unread: false,
    }
}

/// Plays as fast as the test says.
struct ByHand;

impl Playback for ByHand {
    fn follow(&self, heard: &Heard) {
        HEARS.set(heard.ends);
    }
    fn play(&self, seconds: f64) {
        PLAYED.with_borrow_mut(|played| played.push((HEARS.get(), seconds)));
        PLAYHEAD.set(Some(seconds));
    }
    fn stop(&self) {
        PLAYHEAD.set(None);
    }
    fn position(&self) -> Option<f64> {
        PLAYHEAD.get()
    }
    fn silent(&self) -> Option<String> {
        None
    }
    fn level(&self, _piano: f32) {}
    fn strike(&self, _pitches: &[u8]) {}
}

/// The setlists of a store with one set, `name`, whose songs' projects are in `songs`.
fn use_sets(name: &'static str, songs: &'static str) -> Setlists {
    let store = use_hook(|| Rc::new(store(name)));
    let first = shelf_of(&store);
    let (home, shelf) = (
        use_signal(|| editing::listed(&first, "/songs", TODAY)),
        use_signal(|| shelf_of(&store)),
    );
    let (at, mut order) = (use_signal(start), use_signal(|| None));
    let (up, coming) = (use_signal(|| None), use_signal(|| None));
    let show = use_callback({
        let store = store.clone();
        move |set: SetlistId| {
            order.set(
                store
                    .resolve(set)
                    .ok()
                    .map(|set| launcher_model::running_order(&set, &store.library())),
            )
        }
    });
    let act = use_callback(move |change: Change| {
        let (mut home, mut shelf): (Signal<Launcher>, Signal<Shelf>) = (home, shelf);
        for action in change.actions {
            store.execute(action).unwrap();
        }
        let after = shelf_of(&store);
        let amended = order.peek().as_ref().and_then(|order| editing::amended(order, &after));
        order.set(amended);
        shelf.set(after);
        home.set(editing::listed(&shelf_of(&store), "/songs", TODAY));
    });
    let add_chart = use_callback(|(set, entry): (SetlistId, Entry)| ADDED.set(Some((set, entry.from))));
    Setlists {
        home,
        shelf,
        at,
        order,
        up,
        coming,
        act: Some(act),
        add_chart: Some(add_chart),
        show,
        projects: use_hook(|| Projects(Rc::new(move |open| project_in(songs, open)))),
        read: Some(use_hook(|| crate::supply::Reader(Rc::new(slowly)))),
        sign_in: None,
        only_here: None,
    }
}

#[component]
fn Root() -> Element {
    let sets = use_sets("Evening", "/songs");
    let account = AccountSets {
        name: "Your account".to_owned(),
        sets: use_sets("Sunday", "Studio/Songs"),
        shown: use_signal(|| false),
    };
    let supply = use_hook(|| Supply {
        sets: Some(sets),
        account_sets: ACCOUNT.get().then_some(account),
        home_first: true,
        ..Supply::default()
    });
    rsx! {
        KeyflowWindow {
            title: "Keyflow",
            library: vec![loose("Loose", ".kf"), loose("Tide", ".kf"), loose("Riff", ".snippet.kf")],
            open: None,
            supply,
            player: Player(Rc::new(ByHand)),
            ready: move |keyflow| OPENED.with(|opened| opened.set(Some(keyflow))),
        }
    }
}

struct Person {
    window: Headless,
    at: f64,
}

impl Person {
    fn at(size: (u32, u32)) -> Person {
        let mut person = Person {
            window: Headless::new(VirtualDom::new(Root), size, 0.0),
            at: 0.0,
        };
        person.look();
        person
    }

    fn look(&mut self) {
        for _ in 0..6 {
            self.at += 60.0;
            self.window.settle(self.at);
        }
    }

    fn press(&mut self, selector: &str) {
        crate::tests::drawn(&mut self.window, selector, self.at);
        let spot = self.window.middle(selector).unwrap_or_else(|| panic!("{selector} is drawn"));
        self.at += 50.0;
        self.window.down(spot, self.at);
        self.at += 30.0;
        self.window.up(spot, self.at);
        self.look();
    }

    fn has(&self, selector: &str) -> bool {
        self.window.find(selector).is_some()
    }

    /// The set's first page, opened from where the window starts.
    fn at_the_set(size: (u32, u32)) -> Person {
        let mut person = Person::at(size);
        if size == PHONE {
            person.press("[data-phone-setlists]");
        } else {
            person.press("[data-tab=Setlists]");
        }
        person.press("[data-home-setlist=Evening]");
        person
    }

    fn does<T>(&mut self, look: impl FnOnce(Keyflow) -> T) -> T {
        let keyflow = OPENED.with(Cell::get).expect("the window told its state");
        self.window.in_runtime(|| look(keyflow))
    }

    /// The charts open, and where the one shown is in its set.
    fn open(&mut self) -> (Vec<String>, Option<(usize, usize)>) {
        self.does(|keyflow| {
            let titles = keyflow.open_tabs().into_iter().map(|tab| tab.title).collect();
            (titles, keyflow.in_set().map(|here| (here.place, here.songs)))
        })
    }

    fn picture(&mut self, name: &str) {
        if let Some(folder) = std::env::var_os("SETLIST_PICTURES") {
            let folder = std::path::PathBuf::from(folder);
            std::fs::create_dir_all(&folder).unwrap();
            headless_window::write_png(&folder.join(format!("keyflow-{name}.png")), &self.window.pixels()).unwrap();
        }
    }
}

#[test]
fn a_song_of_a_set_opens_its_project_and_next_and_previous_go_through_the_set() {
    for (size, name) in [(LAPTOP, "laptop"), (PHONE, "phone")] {
        let mut person = Person::at_the_set(size);
        person.picture(&format!("{name}-set"));
        person.press("[data-home-song=Harbor]");
        assert_eq!(person.open(), (vec!["Harbor".to_owned()], Some((1, 3))), "{name}");
        assert_eq!(
            person.does(|keyflow| keyflow.chart.peek().from.clone()),
            "/songs/Harbor/Harbor/Harbor.session",
            "its project"
        );
        person.picture(&format!("{name}-chart"));
        // Over the section, in the same tab.
        person.does(|keyflow| keyflow.run(crate::actions::Action::NextSong));
        person.look();
        assert_eq!(person.open(), (vec!["Tide".to_owned()], Some((2, 3))), "{name}");
        // The one after has no project: the last there is.
        person.does(|keyflow| keyflow.run(crate::actions::Action::NextSong));
        assert_eq!(
            person.does(|keyflow| keyflow.said.peek().clone()).as_deref(),
            Some("That's the last song")
        );
        person.does(|keyflow| keyflow.run(crate::actions::Action::PreviousSong));
        person.look();
        assert_eq!(person.open(), (vec!["Harbor".to_owned()], Some((1, 3))), "{name}");
    }
}

/// A chart put in a set is copied into a project there: two documents, which
/// their tabs tell apart.
#[test]
fn a_chart_open_beside_its_copy_in_a_set_has_a_tab_told_from_the_set_s() {
    let mut person = Person::at(LAPTOP);
    person.does(|keyflow| keyflow.open(&loose("Tide", ".kf")));
    person.look();
    person.press("[data-tab=Setlists]");
    person.press("[data-home-setlist=Evening]");
    person.press("[data-home-song=Tide]");
    let both = vec!["Tide".to_owned(), "Tide (Evening)".to_owned()];
    assert_eq!(person.open().0, both);
    // The chart itself shown again: the set's is still the set's.
    let own = person.does(|keyflow| keyflow.open_tabs()[0].id);
    person.does(|keyflow| keyflow.show_tab(own));
    person.look();
    assert_eq!(person.open().0, both);
    person.does(|keyflow| keyflow.close_tab(own));
    person.look();
    assert_eq!(person.open().0, ["Tide"], "alone, it's only called by its title");
}

/// The window's own time gone by: the playhead is read at the screen's pace.
fn heard(person: &mut Person, until: impl Fn(&mut Person) -> bool) -> bool {
    (0..60).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(20));
        person.look();
        until(person)
    })
}

/// The set open on Harbor, playing, its entry going into the next as `transition` says.
fn playing_harbor(transition: Transition) -> Person {
    let mut person = Person::at_the_set(LAPTOP);
    person.does(|keyflow| {
        let sets = keyflow.setlists().unwrap();
        let shelf = sets.shelf.peek().clone();
        let set = shelf.setlists.setlists().next().unwrap();
        let action = SetlistAction::SetEntryTransition {
            setlist: set.id.clone(),
            entry: set.entries[0].id,
            transition,
        };
        sets.act.unwrap().call(Change {
            actions: vec![action],
            then: None,
        });
    });
    person.press("[data-home-song=Harbor]");
    person.does(|keyflow| keyflow.run(crate::actions::Action::Play));
    assert_eq!(PLAYED.with_borrow(Vec::len), 1);
    assert!(HEARS.get() > 0.0);
    person
}

#[test]
fn a_song_that_runs_on_opens_the_next_of_the_set_and_plays_it_from_its_start() {
    let mut person = playing_harbor(Transition::Segue);
    PLAYHEAD.set(Some(HEARS.get() - 0.1));
    assert!(!heard(&mut person, |_| PLAYHEAD.get().is_none()), "not before its end");
    PLAYHEAD.set(Some(HEARS.get()));
    assert!(heard(&mut person, |_| PLAYED.with_borrow(Vec::len) == 2));
    assert_eq!(person.open(), (vec!["Tide".to_owned()], Some((2, 3))));
    assert_eq!(PLAYED.with_borrow(|played| played[1].1), 0.0);
    // The last there is: it ends.
    PLAYHEAD.set(Some(HEARS.get() + 5.0));
    assert!(heard(&mut person, |_| PLAYHEAD.get().is_none()));
    assert_eq!((person.open().1, PLAYED.with_borrow(Vec::len)), (Some((2, 3)), 2));
}

#[test]
fn a_song_that_stops_at_its_end_waits_there() {
    let mut person = playing_harbor(Transition::Stop);
    PLAYHEAD.set(Some(HEARS.get() + 5.0));
    assert!(heard(&mut person, |_| PLAYHEAD.get().is_none()));
    person.look();
    assert_eq!((person.open().1, PLAYED.with_borrow(Vec::len)), (Some((1, 3)), 1));
}

#[test]
fn run_on_into_a_song_still_being_read_it_plays_when_it_comes_and_not_over_another_chart() {
    for other in [false, true] {
        PLAYED.take();
        PLAYHEAD.set(None);
        let mut person = playing_harbor(Transition::Segue);
        SLOW.set(true);
        PLAYHEAD.set(Some(HEARS.get()));
        assert!(heard(&mut person, |_| PLAYHEAD.get().is_none()));
        assert_eq!(PLAYED.with_borrow(Vec::len), 1, "nothing to play yet");
        if other {
            person.does(|keyflow| keyflow.open(&loose("Loose", ".kf")));
        }
        read(&mut person, true);
        let plays = heard(&mut person, |_| PLAYED.with_borrow(Vec::len) == 2);
        assert_eq!(plays, !other);
        SLOW.set(false);
    }
}

#[test]
fn the_strip_steps_through_the_set_and_goes_back_to_it() {
    // A phone's chart alone has it too.
    let mut phone = Person::at_the_set(PHONE);
    phone.press("[data-home-song=Harbor]");
    phone.press("[data-set-step=set.next]");
    assert_eq!(phone.open().1, Some((2, 3)));
    let mut person = Person::at_the_set(LAPTOP);
    person.press("[data-home-song=Harbor]");
    person.press("[data-set-step=set.next]");
    assert_eq!(person.open().1, Some((2, 3)));
    person.press("[data-set-name]");
    let at = person.does(|keyflow| keyflow.setlists().unwrap().at.peek().clone());
    assert!(
        matches!(at.top(), Some(Opened::Setlist(_))) && at.place == Place::Setlists,
        "{at:?}"
    );
    assert_eq!(person.does(|keyflow| keyflow.space()), crate::actions::SpaceId::Setlists);
}

/// The page's colours are Keyflow's again when it's shown a second time.
#[test]
fn the_setlists_wear_keyflows_colours_each_time_they_are_shown() {
    let mut person = Person::at_the_set(LAPTOP);
    // The rail, under the window's own bars: the accent is on its mark and the set lit.
    let rail = |person: &mut Person| {
        let picture = person.window.pixels();
        let row = picture.width as usize * 4;
        let across = row / LAPTOP.0 as usize * 200;
        let rows = picture.rgba.chunks(row).skip(picture.height as usize / 8);
        rows.flat_map(|row| row[..across].to_vec()).collect::<Vec<u8>>()
    };
    let first = rail(&mut person);
    person.press("[data-home-song=Harbor]");
    person.press("[data-set-name]");
    let again = rail(&mut person);
    assert!(first == again, "the rail changed its look");
}

/// The chart is out of sight there: a field's cut, paste and undo are its own.
#[test]
fn keys_on_the_setlists_page_leave_the_open_chart_alone() {
    let mut person = Person::at_the_set(LAPTOP);
    person.press("[data-home-song=Harbor]");
    person.does(|keyflow| keyflow.select(notation_view::gesture::Selected::Bar(2)));
    person.look();
    let text = |person: &mut Person| person.does(|keyflow| keyflow.chart.peek().text.clone());
    let had = text(&mut person);
    person.press("[data-set-name]");
    for (key, ctrl, shift) in [
        ("x", true, false),
        ("v", true, false),
        ("z", true, false),
        ("ArrowUp", true, true),
        ("r", false, false),
    ] {
        assert!(
            !person.does(|keyflow| keyflow.key_down(key, ctrl, false, shift)),
            "{key} is the field's"
        );
        person.look();
    }
    assert_eq!(text(&mut person), had);
    assert!(
        person.does(|keyflow| keyflow.key_down("2", true, false, false)),
        "back to the chart"
    );
}

#[test]
fn a_song_with_no_project_says_so_and_nothing_opens() {
    let mut person = Person::at_the_set(LAPTOP);
    let set = person.does(|keyflow| {
        let sets = keyflow.setlists().unwrap();
        let shelf = sets.shelf.peek();
        shelf.setlists.setlists().next().unwrap().clone()
    });
    let entry = set.entries.last().unwrap().id;
    let why = person.does(|keyflow| {
        let sets = keyflow.setlists().unwrap();
        let playing = editing::Playing { setlist: set.id, entry };
        let open = editing::open_entry(&sets.shelf.peek(), &playing).unwrap();
        keyflow.open_project(&sets, &open)
    });
    assert_eq!(why, Err("Paper has no project yet".to_owned()));
    assert_eq!(person.open(), (vec![], None));
}

#[test]
fn a_set_is_changed_here_as_in_every_app() {
    let mut person = Person::at_the_set(LAPTOP);
    let songs = |person: &mut Person| {
        person.does(|keyflow| {
            let sets = keyflow.setlists().unwrap();
            let shelf = sets.shelf.peek();
            let set = shelf.setlists.setlists().next().unwrap();
            set.entries.iter().filter(|entry| entry.song().is_some()).count()
        })
    };
    assert_eq!(songs(&mut person), 3);
    person.press("[data-home-song=Harbor]");
    person.press("[data-set-name]");
    person.press("[data-set-edit=1]");
    person.picture("laptop-entry");
    // Its last row is under the window's foot at this height: the page scrolls to it.
    let over = person.window.middle("[data-set-inspector] [data-set-key=D]").unwrap();
    for _ in 0..6 {
        person.at += 30.0;
        person.window.wheel(over, 3.0, person.at);
    }
    person.look();
    person.press("[data-set-press=take-out]");
    person.picture("laptop-taken-out");
    assert_eq!(songs(&mut person), 2);
    assert!(person.window.middle("[data-home-song=Harbor]").is_none(), "gone from the list");
    assert!(person.window.middle("[data-home-song=Tide]").is_some());
}

#[test]
fn a_window_with_no_setlists_offers_none() {
    let at: Where = start();
    assert_eq!((at.place, at.top()), (Place::Setlists, None));
    let mut window = Headless::new(
        VirtualDom::new(|| rsx! { KeyflowWindow { title: "Keyflow", library: vec![], open: None, ready: |_| {} } }),
        LAPTOP,
        0.0,
    );
    window.settle(100.0);
    assert!(window.middle("[data-tab=Setlists]").is_none());
}

/// The song being read has come (or can't be read).
fn read(person: &mut Person, comes: bool) {
    let next = READING.with_borrow_mut(|reading| reading.remove(0));
    assert!(next.send(comes).is_ok());
    person.look();
    person.look();
}

#[test]
fn next_pressed_twice_while_a_song_is_read_ends_on_the_last_one_asked_for() {
    SLOW.set(true);
    let mut person = Person::at_the_set(LAPTOP);
    person.press("[data-home-song=Harbor]");
    assert!(
        person.has("[data-setlists-said] [data-opening-song=reading]"),
        "it says it's opening it"
    );
    // Asked for from the song on its way, though none is up yet.
    person.does(|keyflow| keyflow.run(crate::actions::Action::NextSong));
    assert_eq!(person.open().1, None);
    read(&mut person, true);
    read(&mut person, true);
    assert_eq!(person.open(), (vec!["Tide".to_owned()], Some((2, 3))));
}

#[test]
fn a_song_that_cannot_be_read_leaves_the_set_where_it_was_and_says_so() {
    SLOW.set(true);
    let mut person = Person::at_the_set(LAPTOP);
    person.press("[data-home-song=Harbor]");
    read(&mut person, true);
    assert_eq!(person.open().1, Some((1, 3)));
    person.press("[data-set-name]");
    person.press("[data-home-song=Tide]");
    read(&mut person, false);
    assert!(person.has("[data-setlists-said] [data-opening-song=failed]"));
    person.picture("laptop-refused");
    assert_eq!(person.open(), (vec!["Harbor".to_owned()], Some((1, 3))), "still the one up");
}

#[test]
fn the_strip_says_the_key_the_set_plays_a_song_in() {
    let mut person = Person::at_the_set(LAPTOP);
    person.press("[data-home-song=Harbor]");
    assert!(!person.has("[data-set-plays-in]"));
    person.does(|keyflow| {
        let sets = keyflow.setlists().unwrap();
        let set = sets.shelf.peek().setlists.setlists().next().unwrap().clone();
        let key = setlist::SetlistAction::SetEntryKey {
            setlist: set.id.clone(),
            entry: set.entries[0].id,
            key: Some(song_key::Key::minor(9)),
        };
        sets.act.unwrap().call(Change {
            actions: vec![key],
            then: None,
        });
    });
    person.look();
    assert!(person.has("[data-set-plays-in]"));
}

#[test]
fn a_chart_that_is_no_song_yet_is_offered_with_the_songs() {
    let mut person = Person::at_the_set(LAPTOP);
    person.press("[data-home-press=add-songs]");
    assert!(!person.has("[data-set-add-chart=Tide]"), "the library has that song");
    assert!(!person.has("[data-set-add-chart=Riff]"), "a few bars are no song");
    person.picture("laptop-add-chart");
    person.press("[data-set-add-chart=Loose]");
    let (set, from) = ADDED.take().expect("asked for");
    assert_eq!(from, "/charts/Loose.kf");
    let sets = person.does(|keyflow| keyflow.setlists().unwrap());
    assert!(person.does(|_| sets.shelf.peek().setlists.get(&set).is_some()));
    assert!(!person.has("[data-set-add-chart=Loose]"), "not asked for twice");
}

thread_local! {
    static SIGNED_IN: Cell<usize> = const { Cell::new(0) };
}

/// The window with nobody signed in: no setlists, and the way to them.
#[component]
fn SignedOut() -> Element {
    let sets = Setlists {
        home: use_signal(Launcher::default),
        shelf: use_signal(Shelf::default),
        at: use_signal(start),
        order: use_signal(|| None),
        up: use_signal(|| None),
        coming: use_signal(|| None),
        act: None,
        add_chart: None,
        show: use_callback(|_| {}),
        projects: use_hook(|| Projects(Rc::new(|_| Err("none".to_owned())))),
        read: None,
        sign_in: Some(use_callback(|()| SIGNED_IN.set(SIGNED_IN.get() + 1))),
        only_here: None,
    };
    let supply = use_hook(|| Supply {
        sets: Some(sets),
        home_first: true,
        ..Supply::default()
    });
    rsx! {
        KeyflowWindow { title: "Keyflow", library: vec![loose("Loose", ".kf")], open: None, supply, ready: |_| {} }
    }
}

#[test]
fn signed_out_setlists_is_where_it_is_signed_in_and_signs_in() {
    for (size, tab, name) in [(LAPTOP, "[data-tab=Setlists]", "laptop"), (PHONE, "[data-phone-setlists]", "phone")] {
        SIGNED_IN.set(0);
        let mut person = Person {
            window: Headless::new(VirtualDom::new(SignedOut), size, 0.0),
            at: 0.0,
        };
        person.look();
        person.press(tab);
        person.picture(&format!("{name}-signed-out"));
        assert!(!person.has("[data-home-press=new-set]"), "{name}: nothing to keep one in");
        person.press("[data-home-press=sign-in]");
        assert_eq!(SIGNED_IN.get(), 1, "{name}");
    }
}

#[test]
fn an_accounts_setlists_are_chosen_above_the_list_and_a_song_goes_on_in_the_set_it_was_opened_from() {
    ACCOUNT.set(true);
    for (size, name, page) in [(LAPTOP, "laptop", "[data-tab=Setlists]"), (PHONE, "phone", "[data-phone-setlists]")] {
        let mut person = Person::at(size);
        person.press(page);
        person.picture(&format!("{name}-whose-device"));
        assert!(
            person.has("[data-home-setlist=Evening]") && !person.has("[data-home-setlist=Sunday]"),
            "{name}"
        );
        person.press("[data-setlists-of=account]");
        person.picture(&format!("{name}-whose-account"));
        assert!(
            person.has("[data-home-setlist=Sunday]") && !person.has("[data-home-setlist=Evening]"),
            "{name}"
        );
        person.press("[data-home-setlist=Sunday]");
        person.picture(&format!("{name}-whose-set"));
        person.press("[data-home-song=Harbor]");
        let from = |person: &mut Person| person.does(|keyflow| keyflow.chart.peek().from.clone());
        assert_eq!(from(&mut person), "Studio/Songs/Harbor/Harbor/Harbor.session", "{name}");
        // The page is on the device's again: the open song goes on in its own set.
        person.does(|keyflow| {
            let account = keyflow.supply.peek().as_ref().and_then(|supply| supply.account_sets.clone());
            account.unwrap().shown.clone().set(false);
        });
        person.does(|keyflow| keyflow.run(crate::actions::Action::NextSong));
        person.look();
        assert_eq!(from(&mut person), "Studio/Songs/Tide/Tide/Tide.session", "{name}");
        assert_eq!(person.open(), (vec!["Tide".to_owned()], Some((2, 3))), "{name}");
        // Its name goes back to that set.
        person.press("[data-set-name]");
        assert!(person.has("[data-home-song=Harbor]"), "{name}");
        assert!(
            person.does(|keyflow| {
                let account = keyflow.supply.peek().as_ref().and_then(|supply| supply.account_sets.clone());
                *account.unwrap().shown.peek()
            }),
            "{name}"
        );
        // Signed out: the device's alone, with nothing to choose.
        person.does(|keyflow| {
            let mut supply = keyflow.supply;
            supply.write().as_mut().unwrap().account_sets = None;
            keyflow.run(crate::actions::Action::Space(crate::actions::SpaceId::Setlists));
        });
        person.look();
        assert!(!person.has("[data-setlists-of]"), "{name}");
        person.does(|keyflow| {
            let sets = keyflow.setlists().unwrap();
            crate::setlists::go(&sets, start());
        });
        person.look();
        assert!(person.has("[data-home-setlist=Evening]"), "{name}");
    }
    ACCOUNT.set(false);
}

#[test]
fn a_phone_section_press_moves_the_chart_to_its_start() {
    let mut person = Person::at_the_set(PHONE);
    person.press("[data-home-song=Harbor]");
    person.does(|keyflow| {
        keyflow.change_as(false, |chart| {
            chart.type_text("Harbor\n#C 120bpm 4/4\n\nVS 4\nC | Am | F | G\n\nCH 4\nF | G | Am | C\n\nBR 4\nAm | F | G | C\n".into())
        });
        keyflow.touch_done();
    });
    person.look();
    person.press("[data-progress-section=1]");
    assert_eq!(person.does(|keyflow| keyflow.at()), 8.0);
    assert!(person.window.find("[data-progress-song]").unwrap().3 >= 44.);
    person.picture("phone-progress");
}
