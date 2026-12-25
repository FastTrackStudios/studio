//! Play with no show followed: the set's song played here.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use launcher_model::RunningOrder;
use setlist::EntryId;
use signal_pages::{Mode, SignalHost as _, Transport};

use crate::{Asked, Desktop, Now, Plan, SongPlayer};

/// Keeps what it's asked, and is wherever the test says.
#[derive(Clone, Default)]
pub(crate) struct Kept(Rc<(RefCell<Vec<String>>, Cell<Option<Now>>)>);

impl Kept {
    /// Song `entry` played, `seconds` in.
    pub(crate) fn plays(&self, entry: EntryId, seconds: f64) {
        self.0.1.set(Some(Now {
            entry,
            seconds,
            playing: true,
        }));
    }
    fn asked(&self) -> Vec<String> {
        self.0.0.take()
    }
    fn say(&self, what: String, now: Option<Now>) {
        self.0.0.borrow_mut().push(what);
        self.0.1.set(now);
    }
}

impl SongPlayer for Kept {
    fn play(&self, song: Asked) {
        let file = song.session.file_name().expect("a file").to_string_lossy().into_owned();
        let now = Now {
            entry: song.entry,
            seconds: song.from,
            playing: true,
        };
        self.say(format!("play {file} from {}", song.from), Some(now));
    }
    fn stop(&self) {
        self.say("stop".into(), self.now().map(|now| Now { playing: false, ..now }));
    }
    fn seek(&self, seconds: f64) {
        self.say(format!("seek {seconds}"), self.now().map(|now| Now { seconds, ..now }));
    }
    fn forget(&self) {
        self.say("forget".into(), None);
    }
    fn now(&self) -> Option<Now> {
        self.0.1.get()
    }
}

/// A set of two songs, open.
fn open(home: &std::path::Path, song: Option<Kept>) -> (Desktop, Vec<EntryId>) {
    for title in ["Paper Boats", "Harbor"] {
        let folder = home.join("songs").join(title);
        std::fs::create_dir_all(&folder).expect("the song's folder");
        std::fs::write(
            folder.join(format!("{title}.session")),
            session_text::to_text(&project::ProjectState::default()),
        )
        .expect("its session");
    }
    std::fs::create_dir_all(home.join("setlists")).expect("the sets' folder");
    std::fs::write(
        home.join("setlists/Sunday.setlist"),
        "# Sunday\n\n../songs/Paper Boats\n../songs/Harbor\n",
    )
    .expect("the set");
    let desktop = Desktop::open(Plan {
        mode: Mode::Standalone,
        songs: home.join("songs"),
        setlists: home.join("setlists"),
        home: home.join("signal-home"),
        profile: "Worship Guitar".to_owned(),
        setlist: Some("Sunday".to_owned()),
        make_rig: Arc::new(|_| unreachable!("no rig is loaded")),
        song: song.map(|song| Box::new(song) as Box<dyn SongPlayer>),
        session_pass: None,
        rig_pass_file: home.join("rig-link.pass"),
        rig_pass: None,
        rig_port: 0,
        load: false,
        into_rig: false,
    })
    .expect("Signal opens");
    let set = desktop.opens_on().expect("the set");
    let order: RunningOrder = desktop.order(&set).expect("its songs");
    let entries = order.songs().iter().map(|row| row.entry).collect();
    (desktop, entries)
}

#[test]
fn play_with_no_show_plays_the_sets_song_and_the_bar_goes_by_it() {
    let home = tempfile::tempdir().expect("a home");
    let kept = Kept::default();
    let (desktop, entries) = open(home.path(), Some(kept.clone()));
    let tick = desktop.tick();
    assert_eq!((tick.transport, tick.seconds), (Some(false), None), "Play is lit, nothing plays");
    assert!(!desktop.transport(Transport::Seek(3.0)), "nothing on to move");

    assert!(desktop.transport(Transport::Play { from: 0.0 }));
    assert_eq!(kept.asked(), ["play Paper Boats.session from 0"], "the first, before any is chosen");
    kept.0.1.set(kept.now().map(|now| Now { seconds: 12.0, ..now }));
    let tick = desktop.tick();
    assert_eq!(
        (tick.transport, tick.seconds, tick.following),
        (Some(true), Some(12.0), Some((entries[0], true)))
    );

    assert!(desktop.transport(Transport::Seek(3.0)) && desktop.transport(Transport::Stop));
    assert_eq!(kept.asked(), ["seek 3", "stop"]);
    let tick = desktop.tick();
    assert_eq!((tick.transport, tick.seconds), (Some(false), Some(3.0)));

    // Stopped, going to a place in it is where Play is from next.
    desktop.go_to(entries[0], 0);
    assert_eq!(kept.asked(), ["forget"]);
    assert!(desktop.transport(Transport::Play { from: 0.0 }));
    kept.asked();

    // Another song chosen: this one is let go, and Play is that one's.
    desktop.choose(entries[1]);
    assert_eq!(kept.asked(), ["forget"]);
    assert_eq!(desktop.tick().seconds, None);
    assert!(desktop.transport(Transport::Play { from: 4.5 }));
    assert_eq!(kept.asked(), ["play Harbor.session from 4.5"]);
}

/// Stepped on to the next song while one plays: that one plays on, and once
/// it's stopped, Play is the next one's from its start.
#[test]
fn a_song_stepped_on_from_leaves_the_next_its_own_time() {
    let home = tempfile::tempdir().expect("a home");
    let kept = Kept::default();
    let (desktop, _) = open(home.path(), Some(kept.clone()));
    desktop.tick();
    assert!(desktop.transport(Transport::Play { from: 0.0 }));
    kept.0.1.set(kept.now().map(|now| Now { seconds: 210.0, ..now }));
    desktop.tick();
    desktop.step(true);
    kept.asked();
    desktop.tick();
    assert_eq!(kept.asked(), Vec::<String>::new(), "it plays on");
    assert!(desktop.transport(Transport::Stop));
    let tick = desktop.tick();
    assert_eq!((tick.transport, tick.seconds), (Some(false), None));
    assert_eq!(kept.asked(), ["stop", "forget"]);
}

/// The song on tapped again, stopped in the middle of it: Play is from where
/// the set is, as it is for any other song tapped.
#[test]
fn the_song_on_tapped_again_starts_over() {
    let home = tempfile::tempdir().expect("a home");
    let kept = Kept::default();
    let (desktop, entries) = open(home.path(), Some(kept.clone()));
    assert!(desktop.transport(Transport::Play { from: 0.0 }));
    desktop.choose(entries[0]);
    assert_eq!(kept.asked(), ["play Paper Boats.session from 0"], "playing, it plays on");
    assert!(desktop.transport(Transport::Seek(90.0)) && desktop.transport(Transport::Stop));
    kept.asked();
    desktop.choose(entries[0]);
    assert_eq!(kept.asked(), ["forget"]);
}

/// Another set opened: the song of the one before is let go.
#[test]
fn another_set_opened_lets_the_song_go() {
    let home = tempfile::tempdir().expect("a home");
    let kept = Kept::default();
    let (desktop, _) = open(home.path(), Some(kept.clone()));
    std::fs::write(home.path().join("setlists/Monday.setlist"), "# Monday\n\n../songs/Harbor\n").expect("the set");
    assert!(desktop.transport(Transport::Play { from: 0.0 }));
    let sunday = desktop.opens_on().expect("the set");
    desktop.order(&sunday).expect("its songs");
    assert_eq!(kept.asked(), ["play Paper Boats.session from 0"], "the same set again is no other");
    desktop.order(&setlist::SetlistId("monday".to_owned())).expect("its songs");
    assert_eq!(kept.asked(), ["forget"]);
}

#[test]
fn with_nothing_to_play_songs_play_needs_a_show() {
    let home = tempfile::tempdir().expect("a home");
    let (desktop, _) = open(home.path(), None);
    assert_eq!(desktop.tick().transport, None);
    assert!(!desktop.transport(Transport::Play { from: 0.0 }));
}
