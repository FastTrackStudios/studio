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
use keyflow_pages::sharing::Sharing;
use keyflow_pages::state::{Entry, Keyflow, Opener};
use keyflow_pages::supply::{MarksKept, Offer, Reader, Supply};
use project::Project as _;

use crate::desktop;
use keyflow_web_assembly::account::{ASIDE, AccountSets, InMemory as Memory, Later, Place, Signs, Theirs, is_theirs, use_account_sets};
use keyflow_web_assembly::rooms::{Heard, Met, Rooms, Say};
use keyflow_web_assembly::sharing::ByLink;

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

/// Whoever is in a document on Drive's `/sync`: which, who, and what tells them.
type Attending = (String, u64, Box<dyn FnMut(Met)>);

thread_local! {
    /// Drive's `/sync` in memory.
    static MEETING: RefCell<(u64, Vec<Attending>)> = const { RefCell::new((0, Vec::new())) };
}

/// One in a document, until dropped.
struct In {
    doc: String,
    me: u64,
}

impl In {
    fn tell(&self, json: Option<&str>) {
        MEETING.with(|meeting| {
            let mut meeting = meeting.borrow_mut();
            let others = meeting.1.iter_mut().filter(|(doc, who, _)| *doc == self.doc && *who != self.me);
            for (_, _, met) in others {
                met(Met::Heard(Heard {
                    peer: self.me,
                    json: json.map(str::to_owned),
                }));
            }
        });
    }
}

impl Drop for In {
    fn drop(&mut self) {
        self.tell(None);
        MEETING.with(|meeting| meeting.borrow_mut().1.retain(|(_, who, _)| *who != self.me));
    }
}

fn meets(doc: &str, mut met: Box<dyn FnMut(Met)>) -> Say {
    met(Met::There);
    let me = MEETING.with(|meeting| {
        let (last, there) = &mut *meeting.borrow_mut();
        *last += 1;
        there.push((doc.to_owned(), *last, met));
        *last
    });
    let here = In { doc: doc.to_owned(), me };
    Box::new(move |said| here.tell(Some(&said)))
}

fn there() -> usize {
    MEETING.with(|meeting| meeting.borrow().1.len())
}

/// A sign-in that is granted, or isn't.
struct Asked {
    device: Memory,
    grants: Rc<Cell<bool>>,
    /// How often what Drive's client keeps was forgotten.
    forgot: Rc<Cell<usize>>,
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
    fn ran_out(&self) {
        self.forgot.set(self.forgot.get() + 1);
    }
}

/// One device: its folder of charts, and what it keeps of the account.
#[derive(Clone)]
struct Device {
    charts: Rc<tempfile::TempDir>,
    kept: Memory,
    unsent: Memory,
    marks: Memory,
    grants: Rc<Cell<bool>>,
    forgot: Rc<Cell<usize>>,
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
            charts: Rc::new(charts),
            kept,
            unsent: Memory::default(),
            marks: Memory::default(),
            grants: Rc::new(Cell::new(true)),
            forgot: Rc::default(),
        }
    }

    fn path(&self) -> PathBuf {
        self.charts.path().to_owned()
    }

    fn place(&self, sets: AccountSets) -> Place<FakeDrive, Memory> {
        Place {
            sets,
            signs: Rc::new(Asked {
                device: self.kept.clone(),
                grants: self.grants.clone(),
                forgot: self.forgot.clone(),
            }),
            drive,
            rooms: |_, org, who, account| Some(Rooms::met(Rc::new(meets), org.clone(), who, account.clone())),
            sharing: |drive, org, who| {
                Some(Sharing(Rc::new(ByLink {
                    drive: drive.clone(),
                    org: org.clone(),
                    who: who.to_owned(),
                    home: "https://keyflow.example/editor".to_owned(),
                    meets: Rc::new(|| Box::pin(async { Some(true) })),
                })))
            },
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
        struct Given(PathBuf, Device, Got);
        fn root(given: Given) -> Element {
            let looked = use_signal(|| true);
            let refused = use_callback(|_| {});
            let sets = use_account_sets(looked.into(), refused);
            use_hook(|| {
                let theirs: Rc<RefCell<Option<Rc<Theirs<FakeDrive, Memory>>>>> = Rc::default();
                let account = theirs.clone();
                let opener = Opener(Rc::new(move |entry: &Entry, start| {
                    let theirs = account.borrow().clone().filter(|_| is_theirs(&entry.from));
                    let shared = theirs.and_then(|theirs| theirs.live(entry));
                    shared.map_or_else(|| desktop::live(entry, start, &Person { name: "Ann".into() }, Between::NoOne), Ok)
                }));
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
                let made = Theirs::new(given.1.place(sets), keyflow);
                *theirs.borrow_mut() = Some(made.clone());
                *given.2.borrow_mut() = Some((keyflow, made));
            });
            rsx! {}
        }
        let got: Got = Rc::default();
        let mut dom = VirtualDom::new_with_props(root, Given(self.path(), self.clone(), got.clone()));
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
        self.until_with(None, what, there);
    }

    /// As [`until`](Self::until), `other`'s window going on too.
    fn until_with(&mut self, mut other: Option<&mut Window>, what: &str, there: impl Fn(Keyflow) -> bool) {
        let begun = Instant::now();
        while !self.does(&there) {
            assert!(
                begun.elapsed() < Duration::from_secs(20),
                "never: {what}; Home says {:?}, saving {:?}, library {:?}",
                self.says(),
                self.does(|keyflow| keyflow.saving.peek().clone()),
                self.library(),
            );
            self.goes_on();
            if let Some(other) = &mut other {
                other.goes_on();
            }
        }
    }

    fn goes_on(&mut self) {
        // The page reads what arrived as it draws.
        self.does(|keyflow| keyflow.follow_arrived());
        let pause = futures_timer::Delay::new(Duration::from_millis(20));
        {
            let work = std::pin::pin!(self.dom.wait_for_work());
            drop(pollster::block_on(futures_util::future::select(work, pause)));
        }
        self.dom.render_immediate(&mut dioxus::core::NoOpMutations);
    }

    /// A chord set in the song open at `from`, as a tap on the chart does.
    fn sets(&self, from: &str, bar: u32, chord: &str) {
        self.does(|keyflow| {
            let live = keyflow.live_of(from).expect("open");
            let edit = chart::ChartAction::SetChord {
                bar,
                beat: 1,
                chord: chord.into(),
            };
            let edits = session_chart::edit(&live.project.latest().project, &edit).expect("the chart takes it");
            live.project.execute_all(edits).expect("the song takes it");
        });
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
            // What others changed is in the text first, as the window has it.
            keyflow.follow_arrived();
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
    assert_eq!(device.forgot.get(), 1, "Drive's own copies are for nobody else");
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

/// The chart open at `from` in a window has `what` in it.
fn shows(from: &'static str, what: &'static str) -> impl Fn(Keyflow) -> bool {
    move |keyflow| {
        let live = keyflow.live_of(from).expect("open");
        let song = live.project.latest().project;
        session_chart::text_of(&song, &session_chart::open(&song).expect("a chart")).contains(what)
    }
}

/// The phone and the computer of one person.
#[test]
fn a_song_open_on_two_devices_is_edited_on_both_and_one_signs_out() {
    let (phone, computer) = (Device::new(), Device::new());
    let (mut a, mut b) = (phone.window(), computer.window());
    for window in [&mut a, &mut b] {
        window.signs_in();
        window.opens(&window.entry("Harbor Lights", true));
    }
    a.until_with(Some(&mut b), "each sees the other", |keyflow| {
        !keyflow.live_of(HARBOR).expect("open").others().is_empty()
    });
    a.sets(HARBOR, 1, "Am7");
    b.until_with(Some(&mut a), "the phone's chord on the computer", shows(HARBOR, "Am7"));
    b.sets(HARBOR, 2, "Dm9");
    a.until_with(Some(&mut b), "the computer's on the phone", shows(HARBOR, "Dm9"));
    a.types("Em", "Bbm");
    a.until_with(Some(&mut b), "all of it on Drive", |_| {
        on_drive(HARBOR).is_some_and(|text| ["Am7", "Dm9", "Bbm"].iter().all(|chord| text.contains(chord)))
    });
    assert_eq!(there(), 2);

    a.press("Sign out");
    let signed_out = |keyflow: Keyflow| {
        let supply = keyflow.supply.peek();
        let banner = supply.as_ref().and_then(|supply| supply.banner.clone());
        banner.is_some_and(|banner| banner.text.starts_with("You're signed out"))
    };
    a.until_with(Some(&mut b), "the phone signed out", signed_out);
    a.until_with(Some(&mut b), "the phone out of the room", |_| there() == 1);
    assert!(b.does(shows(HARBOR, "Bbm")));
    b.types("Dm9", "Gsus4");
    b.until_with(Some(&mut a), "the computer writes on", drive_has(HARBOR, "Gsus4"));
    let songs = b.library().iter().filter(|from| is_theirs(from)).count();
    assert_eq!(songs, 1, "no copy was made: {:?}", b.library());
}

/// The app is closed at once after an edit that another device was to write.
#[test]
fn an_edit_another_device_was_to_write_is_kept_here_until_that_has_it() {
    let mut both = [Device::new(), Device::new()].map(|device| {
        let mut window = device.window();
        window.signs_in();
        window.opens(&window.entry("Harbor Lights", true));
        (device, window)
    });
    let is_written_elsewhere = |window: &Window| window.does(|keyflow| keyflow.live_of(HARBOR).expect("open").keeper.with().is_some());
    let begun = Instant::now();
    while !both.iter().any(|(_, window)| is_written_elsewhere(window)) {
        assert!(begun.elapsed() < Duration::from_secs(20), "one of them writes the file");
        both.iter_mut().for_each(|(_, window)| window.goes_on());
    }
    // `b` is the one that doesn't.
    both.sort_by_key(|(_, window)| is_written_elsewhere(window));
    let [(_writes, mut a), (computer, mut b)] = both;
    b.types("Em", "Bbm");
    b.does(|_| b.theirs.behind());
    let kept = |device: &Device| {
        let things = device.unsent.things.borrow();
        things.values().any(|bytes| String::from_utf8_lossy(bytes).contains("Bbm"))
    };
    assert!(kept(&computer), "{}", computer.holds());
    b.until_with(Some(&mut a), "the other has it, and it isn't kept here any more", |_| {
        !kept(&computer)
    });
    a.until_with(Some(&mut b), "it's on Drive", drive_has(HARBOR, "Bbm"));
    // Signing out straight after an edit waits for the other to have it.
    b.types("Bbm", "F#m");
    b.press("Sign out");
    b.until_with(Some(&mut a), "signed out", |keyflow| {
        let supply = keyflow.supply.peek();
        let banner = supply.as_ref().and_then(|supply| supply.banner.clone()).expect("said");
        assert!(!banner.text.contains("couldn't"), "{}", banner.text);
        banner.text.starts_with("You're signed out")
    });
    a.until("the last edit on Drive", drive_has(HARBOR, "F#m"));
}

/// The account's setlists as the window has them, their page shown.
fn account_sets(window: &mut Window) -> keyflow_pages::setlists::Setlists {
    let theirs = |keyflow: Keyflow| keyflow.supply.peek().as_ref().and_then(|supply| supply.account_sets.clone());
    window.until("the account's setlists", |keyflow| theirs(keyflow).is_some());
    let mut account = window.does(theirs).expect("there");
    window.does(|_| account.shown.set(true));
    account.sets
}

/// A set called `name` made, as its page makes one, once they are read.
fn makes(window: &mut Window, sets: &keyflow_pages::setlists::Setlists, name: &str) {
    window.until("a set made", |_| {
        if sets.shelf.peek().setlists.setlists().any(|set| set.name == name) {
            return true;
        }
        let new = launcher_model::editing::NewSet {
            name: name.to_owned(),
            ..Default::default()
        };
        let (set, actions) = launcher_model::editing::make(&sets.shelf.peek().setlists, &new).expect("a name");
        let change = launcher_view::editing::Change { actions, then: Some(set) };
        sets.act.expect("they're changed here").call(change);
        false
    });
}

/// Whether a setlist's file on Drive has `name`.
fn set_on_drive(name: &str) -> bool {
    let folder = DocPath::new("Studio/Setlists").expect("a path");
    let listed = pollster::block_on(drive().list(&org(), Some(&folder)));
    listed.is_ok_and(|listed| {
        listed.entries.iter().any(|entry| {
            let read = pollster::block_on(drive().read(&org(), &entry.path));
            read.is_ok_and(|text| String::from_utf8_lossy(&text).contains(name))
        })
    })
}

fn has_account_sets(keyflow: Keyflow) -> bool {
    let supply = keyflow.supply.peek();
    supply.as_ref().is_some_and(|supply| supply.account_sets.is_some())
}

#[test]
fn the_accounts_setlists_are_there_while_signed_in_and_a_change_goes_to_drive() {
    let device = Device::new();
    let mut window = device.window();
    window.signs_in();
    let sets = account_sets(&mut window);
    makes(&mut window, &sets, "Harbor Night");
    window.until("on Drive", |_| set_on_drive("Harbor Night"));
    window.press("Sign out");
    window.until("signed out", |keyflow| !has_account_sets(keyflow));
    window.until("nothing of them on the page", |_| sets.home.peek().setlists.is_empty());
    window.until("nothing of them on the device", |_| !device.holds().contains("Harbor Night"));
}

#[test]
fn a_change_to_a_setlist_that_cant_be_sent_is_said_and_waits_for_the_same_person() {
    let device = Device::new();
    let mut window = device.window();
    window.signs_in();
    let sets = account_sets(&mut window);
    makes(&mut window, &sets, "Tide Night");
    window.until("on Drive", |_| set_on_drive("Tide Night"));
    drive().network(Network::Down);
    makes(&mut window, &sets, "Harbor Night");
    window.until("put away", |_| {
        device.unsent.things.borrow().keys().any(|key| key.starts_with("setlists/"))
    });
    window.press("Sign out");
    window.until("asked", |keyflow| {
        let supply = keyflow.supply.peek();
        supply
            .as_ref()
            .is_some_and(|supply| supply.also.iter().any(|offer| offer.label.starts_with("Keep it")))
    });
    assert!(window.says().contains("your setlists"), "{}", window.says());
    window.press("Keep it on this device and sign out");
    window.until("signed out", |keyflow| !has_account_sets(keyflow));
    window.until("said", |keyflow| {
        let supply = keyflow.supply.peek();
        let banner = supply.as_ref().and_then(|supply| supply.banner.as_ref());
        banner.is_some_and(|banner| banner.text.contains("waits here"))
    });
    assert!(!set_on_drive("Harbor Night"));
    drop(window);
    // The same person, later: sent without its page being looked at.
    drive().network(Network::Up);
    let mut window = device.window();
    window.signs_in();
    window.until("on Drive", |_| set_on_drive("Harbor Night"));
}

fn made_here(keyflow: Keyflow) -> Option<keyflow_pages::made_here::MadeHere> {
    keyflow.supply.peek().as_ref()?.made_here.clone()
}

/// The charts of this computer or iPhone may be another person's: they go
/// only when whoever signed in says so, and it's asked once.
#[test]
fn the_devices_charts_are_asked_for_once_and_moved_only_when_told_to() {
    let device = Device::new();
    let path = device.path();
    std::fs::write(path.join("second.kf"), "Quiet Harbor\n#C 100bpm 4/4\n\nVS 2\nC\nF\n").expect("written");
    let mut window = device.window();
    assert!(window.does(made_here).is_none(), "nobody is signed in");
    window.signs_in();
    window.until("asked", |keyflow| made_here(keyflow).is_some());
    let asked = window.does(made_here).expect("asked");
    assert_eq!((asked.asks, asked.sets, asked.charts), (true, 0, 2));
    assert_eq!(asked.account, "someone");
    window.does(|_| (asked.seen)());
    window.until("known to be asked", |_| device.holds().contains("asked/band/someone"));
    drop(window);

    // Opened again: unanswered is no, and it isn't asked again.
    let mut window = device.window();
    window.until("offered", |keyflow| made_here(keyflow).is_some());
    let offered = window.does(made_here).expect("offered");
    assert!(!offered.asks && offered.charts == 2);
    assert!(path.join("mine.kf").exists() && path.join("second.kf").exists());
    assert_eq!(on_drive("Studio/Songs/Paper Boats/Paper Boats.session"), None);

    window.does(|_| (offered.moves)());
    window.until("moved", |keyflow| {
        made_here(keyflow).is_some_and(|made| !made.moving && made.said.is_some())
    });
    let said = window.does(made_here).expect("said");
    assert_eq!(said.charts, 0, "{:?}", said.said);
    assert!(said.said.expect("said").contains("Moved to someone: 2 charts."));
    for (title, file) in [("Paper Boats", "mine.kf"), ("Quiet Harbor", "second.kf")] {
        assert!(on_drive(&format!("Studio/Songs/{title}/{title}.session")).is_some(), "{title}");
        assert!(path.join(ASIDE).join(file).exists(), "{file} is deleted by nobody");
    }
    window.press("Sign out");
    window.signed_out();
    assert!(window.does(made_here).is_none());
}

/// Two windows of one device, or a sign-in finished twice as two people.
#[test]
fn another_person_signing_in_finds_nothing_of_the_first_ones_in_the_window() {
    let device = Device::new();
    let mut window = device.window();
    window.signs_in();
    window.opens(&window.entry("Harbor Lights", true));
    drive().network(Network::Down);
    window.types("Em", "Am");
    drive().sign_in_as("another");
    *device.kept.sign_in.borrow_mut() = "another".to_owned();
    drive().network(Network::Up);
    window.does(|_| window.theirs.run(Theirs::open));
    window.until("the other's", |keyflow| {
        let supply = keyflow.supply.peek();
        let banner = supply.as_ref().and_then(|supply| supply.banner.clone());
        banner.is_some_and(|banner| banner.text.contains("Signed in as another"))
    });
    assert!(window.does(|keyflow| !keyflow.is_open(HARBOR)), "the first one's tab is closed");
    let song = window.entry("Harbor Lights", true);
    window.opens(&song);
    assert!(window.does(|keyflow| keyflow.chart.peek().text.contains("Em")), "as Drive has it");
    assert!(on_drive(HARBOR).is_some_and(|text| !text.contains("Am")), "not sent as another's");
    assert!(device.holds().contains("Am"), "it waits for who changed it");
}

#[test]
fn a_change_drive_refuses_is_kept_until_the_person_decides() {
    let device = Device::new();
    let mut window = device.window();
    window.signs_in();
    let harbor = DocPath::new(HARBOR).expect("a place");
    drive().read_only(&harbor, true);
    window.opens(&window.entry("Harbor Lights", true));
    window.types("Em", "Am");
    window.until("refused", |keyflow| {
        keyflow.saving.peek().said().is_some_and(|said| said.contains("read-only for you"))
    });
    assert!(device.holds().contains("Am"));
    drop(window);
    device.unsent.close_pages();

    // The app opened again has it, and still doesn't throw it away.
    let mut window = device.window();
    window.until("listed", |keyflow| lists(keyflow, HARBOR));
    window.until("refused again", |keyflow| {
        keyflow.saving.peek().said().is_some_and(|said| said.contains("read-only for you"))
    });
    window.opens(&window.entry("Harbor Lights", true));
    assert!(window.does(|keyflow| keyflow.chart.peek().text.contains("Am")));
    assert!(device.holds().contains("Am"));
    window.press("Sign out");
    window.until("asked", |keyflow| {
        let supply = keyflow.supply.peek();
        supply
            .as_ref()
            .is_some_and(|supply| supply.also.iter().any(|offer| offer.label.starts_with("Keep it on")))
    });
    window.press("Keep it on this device and sign out");
    window.signed_out();
    let kept = desktop::entry(&device.path().join("Harbor Lights/Harbor Lights.session")).expect("a chart of this device");
    assert!(kept.text.contains("Am"));
}

#[test]
fn a_song_of_the_account_is_shared_by_a_link_and_a_chart_of_the_device_is_not() {
    let device = Device::new();
    let mut window = device.window();
    let sharing = |keyflow: Keyflow| keyflow.supply.peek().as_ref().and_then(|supply| supply.sharing.clone());
    assert!(window.does(sharing).is_none(), "nobody is signed in");
    window.signs_in();
    let Sharing(links) = window.does(sharing).expect("signed in");
    assert!(links.holds(HARBOR));
    assert!(!links.holds(&window.entry("Paper Boats", false).from));
    let link = pollster::block_on(links.make(HARBOR, "Harbor Lights", true)).expect("a link");
    assert!(
        link.address.starts_with("https://keyflow.example/editor#share=band/"),
        "{}",
        link.address
    );
    window.press("Sign out");
    window.signed_out();
    assert!(window.does(sharing).is_none(), "gone with the account");
}
