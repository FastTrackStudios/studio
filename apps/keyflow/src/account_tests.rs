//! A window with its own charts and an account on a Drive in memory: signed
//! in to, edited, away from, moved to, and signed out of.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use dioxus::prelude::*;
use drive_access::{DocPath, DriveAccess, OrgId, SignIn};
use drive_access_fake::{FakeDrive, Network};
use keyflow_desktop_assembly::live::{Between, Person};
use keyflow_pages::chart::OpenChart;
use keyflow_pages::state::{Entry, Keyflow, Opener};
use keyflow_pages::supply::{MarksKept, Offer, Reader, Supply};

use crate::desktop;
use keyflow_web_assembly::account::{ASIDE, InMemory as Memory, Later, Place, Signs, Theirs, is_theirs};

const CHART: &str = "Harbor Lights\n#G 92bpm 4/4\n\nVS 2\nG\nC // D //\n\nCH 1\nEm\n";
const HARBOR: &str = "Studio/Songs/Harbor Lights/Harbor Lights.session";

fn org() -> OrgId {
    OrgId("band".to_owned())
}

thread_local! {
    /// The Drive the test's windows reach.
    static DRIVE: RefCell<FakeDrive> = RefCell::new(FakeDrive::new());
    /// How the last save of a chart of the device went.
    static SAVED: RefCell<Result<(), String>> = const { RefCell::new(Ok(())) };
}

fn drive() -> FakeDrive {
    DRIVE.with(|drive| drive.borrow().clone())
}

/// A sign-in that is granted, or isn't.
struct Asked {
    device: Memory,
    grants: Rc<Cell<bool>>,
}

impl Signs for Asked {
    fn signed_in(&self) -> bool {
        !self.device.left.get()
    }
    fn sign_in(&self, _: Option<SignIn>) -> Later<Result<(), String>> {
        let (device, granted) = (self.device.clone(), self.grants.get());
        Box::pin(async move {
            device.left.set(!granted);
            granted.then_some(()).ok_or_else(|| "the page was closed".to_owned())
        })
    }
    fn sign_out(&self) {
        self.device.left.set(true);
    }
}

/// One device: its folder of charts, and what it keeps of the account.
struct Device {
    charts: tempfile::TempDir,
    kept: Memory,
    unsent: Memory,
    marks: Memory,
    grants: Rc<Cell<bool>>,
}

impl Device {
    /// With one chart of its own, nobody signed in, and an account with one song.
    fn new() -> Device {
        let drive = FakeDrive::new();
        drive.add_org(org());
        let made = keyflow_drive::new_song("Harbor Lights", |_| CHART.to_owned(), |_| false).expect("a song");
        drive.put(&org(), &made.held.path, session_text::to_text(&made.held.state));
        DRIVE.with(|shared| *shared.borrow_mut() = drive);
        let kept = Memory::default();
        kept.left.set(true);
        kept.impatient.set(false);
        let charts = tempfile::tempdir().expect("a folder");
        std::fs::write(charts.path().join("mine.kf"), "Paper Boats\n#C 100bpm 4/4\n\nVS 2\nC\nF\n").expect("written");
        Device {
            charts,
            kept,
            unsent: Memory::default(),
            marks: Memory::default(),
            grants: Rc::new(Cell::new(true)),
        }
    }

    fn path(&self) -> PathBuf {
        self.charts.path().to_owned()
    }

    fn place(&self) -> Place<FakeDrive, Memory> {
        Place {
            signs: Rc::new(Asked {
                device: self.kept.clone(),
                grants: self.grants.clone(),
            }),
            drive,
            leave: |_, _| {},
            kept: self.kept.clone(),
            unsent: self.unsent.clone(),
            marks: self.marks.clone(),
            charts: Some(self.path()),
            entry: desktop::entry,
            settled: |_| {
                let went = SAVED.with(|saved| saved.borrow().clone());
                Box::pin(async move { went })
            },
        }
    }

    /// The app opened: as `desktop.rs` wires it, its charts saved at once.
    fn window(&self) -> Window {
        type Got = Rc<RefCell<Option<(Keyflow, Rc<Theirs<FakeDrive, Memory>>)>>>;
        #[derive(Clone)]
        struct Given(PathBuf, Rc<Cell<Option<Place<FakeDrive, Memory>>>>, Got);
        fn root(given: Given) -> Element {
            use_hook(|| {
                let opener = Opener(Rc::new(|entry: &Entry, start| {
                    desktop::live(entry, start, &Person { name: "Ann".into() }, Between::NoOne)
                }));
                let theirs: Rc<RefCell<Option<Rc<Theirs<FakeDrive, Memory>>>>> = Rc::default();
                let account = theirs.clone();
                let saved = EventHandler::new(move |chart: OpenChart| match is_theirs(&chart.from) {
                    true => account.borrow().as_ref().expect("signed in").changed(chart),
                    false => std::fs::write(&chart.from, &chart.text).expect("written"),
                });
                let own = MarksKept(Rc::new(|from: &str, mine| {
                    let kept = crate::marks::keep(Path::new(from), "Ann", &mine);
                    Box::pin(async move { kept })
                }));
                let supply = Supply {
                    folder: Some(given.0.clone()),
                    marks: Some(own),
                    // As the device's setlists read a song's project.
                    read: Some(Reader(Rc::new(|entry: &Entry| {
                        let read = crate::sets::read(entry);
                        Box::pin(async move { read })
                    }))),
                    ..Supply::default()
                };
                let (charts, _) = desktop::library(std::slice::from_ref(&given.0));
                let supply = Supply {
                    home_first: true,
                    ..supply
                };
                let keyflow = Keyflow::new(charts, None, Some(saved), None, Some(opener), Some(supply));
                let made = Theirs::new(given.1.take().expect("once"), keyflow);
                *theirs.borrow_mut() = Some(made.clone());
                *given.2.borrow_mut() = Some((keyflow, made));
            });
            rsx! {}
        }
        let got: Got = Rc::default();
        let place = Rc::new(Cell::new(Some(self.place())));
        let mut dom = VirtualDom::new_with_props(root, Given(self.path(), place, got.clone()));
        dom.rebuild_in_place();
        let (keyflow, theirs) = got.borrow_mut().take().expect("made");
        Window { dom, keyflow, theirs }
    }

    /// Everything kept on the device of the account, as text.
    fn holds(&self) -> String {
        [&self.kept, &self.unsent, &self.marks]
            .iter()
            .flat_map(|store| {
                let things = store.things.borrow();
                things
                    .iter()
                    .map(|(key, bytes)| format!("{key}: {}\n", String::from_utf8_lossy(bytes)))
                    .collect::<Vec<_>>()
            })
            .collect()
    }
}

struct Window {
    dom: VirtualDom,
    keyflow: Keyflow,
    theirs: Rc<Theirs<FakeDrive, Memory>>,
}

impl Window {
    /// Something done in the window.
    fn does<T>(&self, what: impl FnOnce(Keyflow) -> T) -> T {
        self.dom.in_scope(ScopeId::ROOT, || what(self.keyflow))
    }

    /// The window run until `there`, or it's said what wasn't.
    fn until(&mut self, what: &str, there: impl Fn(Keyflow) -> bool) {
        let begun = Instant::now();
        while !self.does(&there) {
            assert!(
                begun.elapsed() < Duration::from_secs(20),
                "never: {what}; Home says {:?}, saving {:?}, library {:?}",
                self.says(),
                self.does(|keyflow| keyflow.saving.peek().clone()),
                self.library(),
            );
            let pause = futures_timer::Delay::new(Duration::from_millis(20));
            {
                let work = std::pin::pin!(self.dom.wait_for_work());
                drop(pollster::block_on(futures_util::future::select(work, pause)));
            }
            self.dom.render_immediate(&mut dioxus::core::NoOpMutations);
        }
    }

    fn says(&self) -> String {
        self.does(|keyflow| {
            let supply = keyflow.supply.peek();
            supply
                .as_ref()
                .and_then(|supply| supply.banner.as_ref().map(|banner| banner.text.clone()))
                .unwrap_or_default()
        })
    }

    /// Home's button called `label` pressed.
    fn press(&self, label: &str) {
        let offer = self.does(|keyflow| {
            let supply = keyflow.supply.peek();
            let supply = supply.as_ref().expect("supplied");
            let mut offers = supply
                .banner
                .iter()
                .filter_map(|banner| banner.offer.clone())
                .chain(supply.also.clone());
            offers.find(|offer: &Offer| offer.label == label)
        });
        let offer = offer.unwrap_or_else(|| panic!("no {label:?} beside {:?}", self.says()));
        self.does(|_| (offer.press)());
    }

    fn library(&self) -> Vec<String> {
        self.does(|keyflow| keyflow.library.peek().iter().map(|entry| entry.from.clone()).collect())
    }

    fn entry(&self, title: &str, account: bool) -> Entry {
        let found = self.does(|keyflow| {
            let library = keyflow.library.peek();
            library
                .iter()
                .find(|entry| entry.title == title && is_theirs(&entry.from) == account)
                .cloned()
        });
        found.unwrap_or_else(|| panic!("no {title:?} in {:?}", self.library()))
    }

    fn signs_in(&mut self) {
        self.press("Sign in");
        self.until("signed in", |keyflow| lists(keyflow, HARBOR));
    }

    fn opens(&mut self, entry: &Entry) {
        self.does(|keyflow| keyflow.open(entry));
        let from = entry.from.clone();
        self.until("the chart open", move |keyflow| keyflow.chart.peek().from == from);
    }

    fn types(&self, was: &str, now: &str) {
        self.does(|keyflow| {
            let mut editor = keyflow.editor;
            let text = keyflow.chart.peek().text.replacen(was, now, 1);
            assert_ne!(text, keyflow.chart.peek().text, "{was} is in it");
            editor.with_mut(|editor| editor.doc = text.as_str().into());
            keyflow.flush_typed();
            keyflow.stop_typing();
        });
    }

    fn signed_out(&mut self) {
        self.until("signed out", |keyflow| {
            let supply = keyflow.supply.peek();
            let banner = supply.as_ref().and_then(|supply| supply.banner.clone());
            banner.is_some_and(|banner| banner.text.starts_with("You're signed out"))
        });
        assert!(self.library().iter().all(|from| !is_theirs(from)), "{:?}", self.library());
        assert!(!self.does(|keyflow| keyflow.open_charts().iter().any(|chart| is_theirs(&chart.from))));
    }
}

fn lists(keyflow: Keyflow, from: &str) -> bool {
    keyflow.library.peek().iter().any(|entry| entry.from == from)
}

/// The chart text of the song at `path` on Drive now.
fn on_drive(path: &str) -> Option<String> {
    let bytes = pollster::block_on(drive().read(&org(), &DocPath::new(path).expect("a path"))).ok()?;
    let song = session_text::from_text(&String::from_utf8(bytes).expect("text")).expect("a song");
    let document = session_chart::open(&song).expect("a chart");
    Some(session_chart::text_of(&song, &document))
}

fn drive_has(path: &'static str, what: &'static str) -> impl Fn(Keyflow) -> bool {
    move |_| on_drive(path).is_some_and(|text| text.contains(what))
}

#[test]
fn signed_in_the_accounts_songs_are_beside_the_devices_and_an_edit_goes_to_drive() {
    let device = Device::new();
    let mut window = device.window();
    assert!(window.says().contains("Sign in to have"), "{}", window.says());
    let mine = device.path().join("mine.kf").display().to_string();
    assert_eq!(window.library(), [mine.clone()]);
    // Closed without signing in: said, and nothing else changes.
    device.grants.set(false);
    window.press("Sign in");
    window.until("told", |keyflow| {
        let supply = keyflow.supply.peek();
        supply.as_ref().is_some_and(|supply| {
            supply
                .banner
                .as_ref()
                .is_some_and(|banner| banner.text.contains("the page was closed"))
        })
    });
    device.grants.set(true);
    window.signs_in();
    assert_eq!(window.library(), [mine.clone(), HARBOR.to_owned()]);
    assert!(window.says().contains("someone"), "{}", window.says());

    let song = window.entry("Harbor Lights", true);
    window.opens(&song);
    window.types("Em", "Am");
    window.until("the edit on Drive", drive_has(HARBOR, "Am"));
    // One of the device's goes to its file and nowhere else, a new one too.
    let own = window.entry("Paper Boats", false);
    window.opens(&own);
    window.types("F", "Dm");
    assert!(std::fs::read_to_string(&mine).expect("read").contains("Dm"));
    window.does(|keyflow| keyflow.new_chart()).expect("a new chart");
    window.types("r1", "G");
    assert!(!is_theirs(&window.does(|keyflow| keyflow.chart.peek().from.clone())));
    assert!(
        !window.does(|keyflow| keyflow.library.peek()[0].unread),
        "read from its file, not from Drive"
    );
}

#[test]
fn a_change_made_elsewhere_meanwhile_is_merged() {
    let device = Device::new();
    let mut window = device.window();
    window.signs_in();
    window.opens(&window.entry("Harbor Lights", true));
    let other = keyflow_drive::Account::new(drive(), org());
    let path = DocPath::new(HARBOR).expect("a path");
    let song = pollster::block_on(other.open(&path)).expect("read");
    let mut theirs = Entry {
        title: "Harbor Lights".into(),
        from: HARBOR.into(),
        text: String::new(),
        song: Some(Box::new(song)),
        snippet: false,
        unread: false,
    }
    .opened();
    let chord = chart::ChartAction::SetChord {
        bar: 1,
        beat: 1,
        chord: "Bm".into(),
    };
    theirs.apply(&chord).expect("applied");
    pollster::block_on(other.write(&path, *theirs.song.expect("a song"), &mut |_, _| None)).expect("written");
    window.types("Em", "Am");
    window.until("both on Drive", |_| {
        on_drive(HARBOR).is_some_and(|text| text.contains("Am") && text.contains("Bm"))
    });
}

#[test]
fn what_is_changed_with_no_network_outlasts_the_app_and_is_sent_when_it_is_back() {
    let device = Device::new();
    let mut window = device.window();
    window.signs_in();
    window.opens(&window.entry("Harbor Lights", true));
    drive().network(Network::Down);
    window.types("Em", "Am");
    // Closed at once, before anything was written: put away as it goes.
    window.theirs.put_away();
    drop(window);
    device.unsent.close_pages();
    let mut window = device.window();
    window.until("listed as last seen", |keyflow| lists(keyflow, HARBOR));
    assert!(window.says().contains("No connection"), "{}", window.says());
    window.opens(&window.entry("Harbor Lights", true));
    assert!(window.does(|keyflow| keyflow.chart.peek().text.contains("Am")), "as it was left");
    assert!(on_drive(HARBOR).is_none(), "no network");
    drive().network(Network::Up);
    window.press("Try again");
    window.until("sent", drive_has(HARBOR, "Am"));
}

#[test]
fn a_chart_is_moved_when_asked_and_the_one_here_is_put_aside() {
    let device = Device::new();
    let mut window = device.window();
    window.signs_in();
    let mine = window.entry("Paper Boats", false);
    let bring = window.does(|keyflow| {
        keyflow
            .supply
            .peek()
            .as_ref()
            .and_then(|supply| supply.shelf.clone())
            .expect("a shelf")
            .bring
    });
    const THERE: &str = "Studio/Songs/Paper Boats/Paper Boats.session";
    // With no network it stays, and says so.
    drive().network(Network::Down);
    window.does(|_| bring(&mine));
    window.until("refused", |keyflow| {
        let supply = keyflow.supply.peek();
        supply.as_ref().is_some_and(|supply| {
            supply
                .banner
                .as_ref()
                .is_some_and(|banner| banner.text.contains("still on this device"))
        })
    });
    drive().network(Network::Up);
    assert!(device.path().join("mine.kf").exists() && on_drive(THERE).is_none());
    window.does(|_| bring(&mine));
    window.until("moved", |keyflow| lists(keyflow, THERE) && !lists(keyflow, &mine.from));
    assert!(on_drive(THERE).is_some_and(|text| text.contains("Paper Boats")));
    let aside = device.path().join(ASIDE).join("mine.kf");
    assert!(std::fs::read_to_string(aside).expect("put aside").contains("Paper Boats"));
    window.opens(&window.entry("Paper Boats", true));
    // The app opened again lists it once, the account's.
    let titles: Vec<String> = desktop::library(&[device.path()]).0.into_iter().map(|entry| entry.title).collect();
    assert_eq!(titles, Vec::<String>::new());
}

#[test]
fn a_project_of_the_devices_own_setlists_is_still_read_from_its_file() {
    let device = Device::new();
    let made = keyflow_drive::new_song("Tide", |_| CHART.replace("Harbor Lights", "Tide"), |_| false).expect("a song");
    let project = device.path().join("Tide.session");
    std::fs::write(&project, session_text::to_text(&made.held.state)).expect("written");
    let mut window = device.window();
    window.signs_in();
    window.opens(&Entry {
        title: "Tide".into(),
        from: project.display().to_string(),
        text: String::new(),
        song: None,
        snippet: false,
        unread: true,
    });
    assert!(window.does(|keyflow| keyflow.chart.peek().text.contains("Em")));
}

#[test]
fn a_song_with_recordings_beside_it_stays() {
    let folder = tempfile::tempdir().expect("a folder");
    let song = folder.path().join("Tide");
    std::fs::create_dir(&song).expect("made");
    std::fs::write(song.join("Tide.session"), "").expect("written");
    assert_eq!(
        keyflow_web_assembly::account::goes(&song.join("Tide.session")),
        Ok(vec![song.clone()])
    );
    std::fs::write(song.join("take.wav"), "").expect("written");
    assert!(keyflow_web_assembly::account::goes(&song.join("Tide.session")).is_err());
}

#[test]
fn signed_out_nothing_of_the_account_is_left_and_the_last_change_was_sent() {
    let device = Device::new();
    let mut window = device.window();
    window.signs_in();
    window.opens(&window.entry("Harbor Lights", true));
    window.types("Em", "Am");
    window.press("Sign out");
    window.signed_out();
    assert!(on_drive(HARBOR).is_some_and(|text| text.contains("Am")), "sent first");
    let left = device.holds();
    assert!(!left.contains("Harbor") && !left.contains("Am"), "{left}");
    assert_eq!(window.library().len(), 1, "the device's own chart stays");
    // Late work of the account's brings nothing back.
    let waited = Instant::now();
    window.until("a moment", |_| waited.elapsed() > Duration::from_millis(1200));
    assert!(!device.holds().contains("Harbor"), "{}", device.holds());
}

#[test]
fn what_cant_be_sent_is_said_and_kept_here_only_when_asked() {
    let device = Device::new();
    let mut window = device.window();
    window.signs_in();
    window.opens(&window.entry("Harbor Lights", true));
    drive().network(Network::Down);
    window.types("Em", "Am");
    window.press("Sign out");
    window.until("asked", |keyflow| {
        let supply = keyflow.supply.peek();
        supply
            .as_ref()
            .is_some_and(|supply| supply.banner.as_ref().is_some_and(|banner| banner.text.contains("still signed in")))
    });
    assert!(window.says().contains("“Harbor Lights”"), "{}", window.says());
    assert!(!device.kept.left.get());
    assert!(window.library().contains(&HARBOR.to_owned()));
    window.press("Keep it on this device and sign out");
    window.signed_out();
    let kept = device.path().join("Harbor Lights/Harbor Lights.session");
    let entry = desktop::entry(&kept).expect("a chart of this device");
    assert!(entry.text.contains("Am"), "{}", entry.text);
    assert!(window.library().contains(&kept.display().to_string()));
    assert!(!device.holds().contains("Harbor"), "{}", device.holds());
}

#[test]
fn a_sign_in_that_runs_out_keeps_what_waits_for_the_same_person() {
    let device = Device::new();
    let mut window = device.window();
    window.signs_in();
    window.opens(&window.entry("Harbor Lights", true));
    drive().network(Network::Down);
    window.types("Em", "Am");
    // The issuer ended it.
    device.kept.left.set(true);
    window.does(|_| window.theirs.run(Theirs::open));
    window.until("said", |keyflow| {
        let supply = keyflow.supply.peek();
        supply
            .as_ref()
            .is_some_and(|supply| supply.banner.as_ref().is_some_and(|banner| banner.text.contains("sign-in ran out")))
    });
    assert!(window.library().iter().all(|from| !is_theirs(from)));
    drive().network(Network::Up);
    window.signs_in();
    window.until("sent", drive_has(HARBOR, "Am"));
}

/// Marks that aren't on Drive aren't the person's own only: another's wait
/// here too, and a newer version's can't be sent by this one.
#[test]
fn signing_out_leaves_marks_that_are_not_on_drive() {
    let device = Device::new();
    let theirs = format!("marks/another/{HARBOR}");
    let newer = format!("marks/someone/{HARBOR}");
    let is_there = |key: &str| device.marks.things.borrow().contains_key(key);
    device.marks.things.borrow_mut().insert(theirs.clone(), b"{}".to_vec());
    let mut window = device.window();
    window.signs_in();
    device
        .marks
        .things
        .borrow_mut()
        .insert(newer.clone(), b"a newer version's".to_vec());
    let list = serde_json::to_vec(&[HARBOR]).expect("json");
    device.marks.things.borrow_mut().insert("marked/someone".into(), list);
    window.press("Sign out");
    window.until("asked", |keyflow| {
        let supply = keyflow.supply.peek();
        let banner = supply.as_ref().and_then(|supply| supply.banner.as_ref());
        banner.is_some_and(|banner| banner.text.contains("still signed in"))
    });
    window.press("Keep it on this device and sign out");
    window.signed_out();
    assert!(is_there(&theirs) && is_there(&newer), "{}", device.holds());
}

/// A change its file hasn't: the older one isn't what moves, and the chart
/// stays open with the change in it.
#[test]
fn a_chart_whose_last_save_failed_is_not_moved() {
    let device = Device::new();
    let mut window = device.window();
    window.signs_in();
    let mine = window.entry("Paper Boats", false);
    window.opens(&mine);
    SAVED.with(|saved| *saved.borrow_mut() = Err("the last change to it couldn't be saved".into()));
    window.does(|keyflow| {
        let supply = keyflow.supply.peek().clone();
        (supply.and_then(|supply| supply.shelf).expect("a shelf").bring)(&mine);
    });
    window.until("refused", |keyflow| {
        let supply = keyflow.supply.peek();
        let banner = supply.as_ref().and_then(|supply| supply.banner.as_ref());
        banner.is_some_and(|banner| banner.text.contains("couldn't be saved"))
    });
    assert!(device.path().join("mine.kf").exists());
    assert!(window.does(|keyflow| keyflow.is_open(&mine.from)));
    assert!(on_drive("Studio/Songs/Paper Boats/Paper Boats.session").is_none());
}
