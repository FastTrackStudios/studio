//! What Signal's headless tests share: the made-up library in a folder of
//! the test's own (one song's session given a rig of its own), Signal's
//! desktop on it with a rig that needs no sound card, and its window drawn
//! with no screen.

#![allow(dead_code, reason = "each test uses part of it")]

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use dioxus::prelude::*;
use setlist::{EntryId, SetlistStore as _};
use signal_assembly::{Desktop, Made, Plan};
use signal_pages::{HostRef, Mode, SignalApp, SignalAppProps};
use signal_performance::Profile;
use signal_performance_fake::FakeRig;

/// The profile song two's session holds.
pub const SONG_RIG: &str = "Song Two Rig";

/// The test rig's MIDI inputs, and whether it's played from each.
pub const INPUTS: [(&str, bool); 2] = [("Keys", true), ("Faders", false)];

/// The made-up library under `root`.
pub struct Library {
    pub songs: PathBuf,
    pub setlists: PathBuf,
    /// The set's songs here: entry, title, session folder.
    pub entries: Vec<(EntryId, String, PathBuf)>,
}

fn today() -> i64 {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(since.as_secs() / 86_400).unwrap_or_default()
}

/// The made-up library in `root`, song two's session holding a rig
/// ([`SONG_RIG`]) as a session's Signal fx holds one.
pub fn library(root: &Path) -> Library {
    let folders = library_bundle::Folders::in_root(root);
    let store = signal_assembly::setlist_store(&folders.songs, &folders.setlists);
    library_bundle::give_made_up(&folders, today(), &*store).expect("the made-up library");
    let set = library_bundle::setlist_named(&store, library_bundle::MADE_UP_SET).expect("the made-up set");
    let resolved = store.resolve(set).expect("the set resolves");
    let order = launcher_model::running_order(&resolved, &store.library());
    let entries: Vec<(EntryId, String, PathBuf)> = order
        .songs()
        .iter()
        .filter_map(|row| match &row.what {
            launcher_model::RowKind::Song { folder: Some(folder), .. } => Some((row.entry, row.title.clone(), PathBuf::from(folder))),
            _ => None,
        })
        .collect();
    assert!(entries.len() >= 2, "the made-up set has songs here");
    let session = library_bundle::session_file(&entries[1].2).expect("song two's session");
    let mut text = std::fs::read_to_string(&session).unwrap_or_default();
    text.push_str(&signal_chains(&rig_named(SONG_RIG)));
    std::fs::write(&session, text).expect("song two's rig written");
    Library {
        songs: folders.songs,
        setlists: folders.setlists,
        entries,
    }
}

/// A profile called `name` (the starter's patches).
pub fn rig_named(name: &str) -> Profile {
    let mut profile = signal_performance::worship_bass("captures");
    profile.name = name.to_owned();
    profile
}

/// A `signal-chains` block holding `profile` on a Signal fx, as a session
/// writes it.
fn signal_chains(profile: &Profile) -> String {
    let json = serde_json::to_string(profile).expect("a profile");
    let mut state = String::from("\"");
    for c in json.chars() {
        match c {
            '"' => state.push_str("\\\""),
            '\\' => state.push_str("\\\\"),
            '\n' => state.push_str("\\n"),
            c => state.push(c),
        }
    }
    state.push('"');
    format!(
        "\nsignal-chains (\n    {{owner {{track 99}}, name \"Rig\", lanes ({{name \"Main\", blocks ({{id \"99\", name \"Signal\", bypass false, kind {{signal \"signal\"}}, state {state}}})}})}}\n)\n"
    )
}

/// The rigs made, by profile name, in order (made on Signal's loading
/// thread, so shared through a lock).
#[derive(Clone, Default)]
pub struct Rigs(Arc<Mutex<Vec<String>>>);

impl Rigs {
    pub fn borrow(&self) -> MutexGuard<'_, Vec<String>> {
        self.0.lock().expect("the rigs made")
    }
}

/// What a rig's making waits at (captures to read, a device to open): open,
/// unless [`shut`](Gate::shut) until its [`Opener`] is dropped.
#[derive(Clone, Default)]
pub struct Gate(Arc<(Mutex<bool>, Condvar)>);

/// Opens its gate when dropped: a test that fails halfway lets the loading
/// thread go too. Make it after the desktop, so it goes first.
pub struct Opener(Gate);

impl Gate {
    pub fn shut() -> Gate {
        Gate(Arc::new((Mutex::new(true), Condvar::new())))
    }

    pub fn opener(&self) -> Opener {
        Opener(self.clone())
    }

    fn pass(&self) {
        let shut = self.0.0.lock().expect("the gate");
        drop(self.0.1.wait_while(shut, |shut| *shut).expect("the gate"));
    }
}

impl Drop for Opener {
    fn drop(&mut self) {
        *self.0.0.0.lock().expect("the gate") = false;
        self.0.0.1.notify_all();
    }
}

/// Signal's desktop on `library` in `mode`, its rigs made with no sound
/// card (each one's profile name kept in what it returns).
pub fn desktop(root: &Path, library: &Library, mode: Mode, session_pass: Option<String>) -> (HostRef, Rigs) {
    desktop_with(root, library, mode, session_pass, false, Gate::default())
}

/// [`desktop`], loading its rig at the start (`load`, as a remembered rig
/// does), each rig made only once `gate` is open.
pub fn desktop_with(root: &Path, library: &Library, mode: Mode, session_pass: Option<String>, load: bool, gate: Gate) -> (HostRef, Rigs) {
    let (desktop, made) = open_desktop_with(root, library, mode, session_pass, load, gate);
    (HostRef(desktop), made)
}

/// [`desktop`], kept as the desktop itself (its agents' side is reached
/// through it).
pub fn open_desktop(root: &Path, library: &Library, mode: Mode, session_pass: Option<String>) -> (Rc<Desktop>, Rigs) {
    open_desktop_with(root, library, mode, session_pass, false, Gate::default())
}

/// [`open_desktop`], loading at the start and each rig waiting for `gate`.
pub fn open_desktop_with(
    root: &Path,
    library: &Library,
    mode: Mode,
    session_pass: Option<String>,
    load: bool,
    gate: Gate,
) -> (Rc<Desktop>, Rigs) {
    let made = Rigs::default();
    let kept = made.clone();
    let host = Desktop::open(Plan {
        mode,
        songs: library.songs.clone(),
        setlists: library.setlists.clone(),
        home: root.join("signal-home"),
        profile: "Worship Guitar".to_owned(),
        setlist: Some(library_bundle::MADE_UP_SET.to_owned()),
        make_rig: Arc::new(move |profile: &Profile| {
            gate.pass();
            kept.borrow().push(profile.name.clone());
            Ok(Made {
                rig: Arc::new(FakeRig::new(&profile.rig_patches()).with_inputs(&INPUTS)),
                device: "Test rig".to_owned(),
                block: 128,
            })
        }),
        session_pass,
        song: None,
        rig_pass_file: root.join("rig-link.pass"),
        rig_pass: None,
        rig_port: 0,
        load,
        into_rig: false,
    })
    .expect("Signal opens");
    (Rc::new(host), made)
}

/// Signal's window, drawn with no screen.
pub struct Run {
    pub window: headless_window::Headless,
    pub step: &'static str,
    started: Instant,
}

/// Signal with no Pro faces: the factory's are 150 MB to read, and only
/// what they draw needs them.
#[component]
fn Faceless(host: HostRef, width: f64) -> Element {
    effect_panel::window::use_faces_provider(|| face_library::Library::open(Vec::new(), effect_schemas::all()));
    rsx! { SignalApp { host, width } }
}

impl Run {
    pub fn open(host: HostRef, size: (u32, u32)) -> Run {
        let width = f64::from(size.0);
        Run::on(VirtualDom::new_with_props(Faceless, FacelessProps { host, width }), size)
    }

    /// Signal with the blocks' own faces, as it opens.
    pub fn with_faces(host: HostRef, size: (u32, u32)) -> Run {
        Run::on(
            VirtualDom::new_with_props(SignalApp, SignalAppProps::new(host, f64::from(size.0))),
            size,
        )
    }

    fn on(vdom: VirtualDom, size: (u32, u32)) -> Run {
        let started = Instant::now();
        let window = headless_window::Headless::new(vdom, size, 0.0);
        Run {
            window,
            step: "opening",
            started,
        }
    }

    pub fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1e3
    }

    pub fn frame(&mut self) {
        let now = self.now();
        self.window.settle(now);
    }

    /// Frames until `done`, at most `most`; `between` run before each.
    pub fn until_with(&mut self, what: &str, most: Duration, mut between: impl FnMut(&mut Run), done: impl Fn(&Run) -> bool) {
        let until = Instant::now() + most;
        loop {
            between(self);
            self.frame();
            if done(self) {
                return;
            }
            assert!(
                Instant::now() < until,
                "{}: {what} never came; on screen:\n{}",
                self.step,
                self.marks()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Signal opened, as it opens with no start page (docs/apps.md): the
    /// rig's whole screen, the set (when one's open) in its sidebar.
    pub fn opened(&mut self) {
        self.until("the rig's screen", Duration::from_secs(20), |run| {
            run.has("[data-signal-live=screen]")
        });
    }

    pub fn until(&mut self, what: &str, most: Duration, done: impl Fn(&Run) -> bool) {
        self.until_with(what, most, |_| {}, done);
    }

    /// What's on screen, for a failure: each element's `data-*` and text.
    pub fn marks(&self) -> String {
        let tree = self.window.tree();
        tree.elements
            .iter()
            .filter(|element| {
                element.shown.2 > 0.0
                    && element
                        .attrs
                        .iter()
                        .any(|(name, value)| name.starts_with("data-") && !value.is_empty())
            })
            .map(|element| format!("{:?} {}", element.attrs, element.text))
            .take(60)
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn has(&self, selector: &str) -> bool {
        self.window.find(selector).is_some()
    }

    /// The text of what `selector` finds.
    pub fn text(&self, selector: &str) -> String {
        let tree = self.window.tree();
        headless_window::find_in(&tree, selector, self.window.size())
            .map(|element| element.text.clone())
            .unwrap_or_default()
    }

    pub fn tap(&mut self, selector: &str) {
        let at = self
            .window
            .middle(selector)
            .unwrap_or_else(|| panic!("{}: nothing at {selector}; on screen:\n{}", self.step, self.marks()));
        let now = self.now();
        self.window.move_to(at, false, now);
        self.window.down(at, now);
        self.window.up(at, now + 16.0);
        self.frame();
    }

    /// Every shown element's value of attribute `name`, with its text and
    /// its children's.
    pub fn values(&self, name: &str) -> Vec<(String, String)> {
        let tree = self.window.tree();
        tree.elements
            .iter()
            .enumerate()
            .filter(|(_, element)| element.shown.2 > 0.0)
            .filter_map(|(at, element)| {
                let value = element.attr(name)?.to_owned();
                // Its own text, and the next few elements' (its children's).
                let text: Vec<&str> = tree.elements[at..].iter().take(4).map(|each| each.text.as_str()).collect();
                Some((value, text.join(" ")))
            })
            .collect()
    }

    /// Whether an element's attribute `name` is `value` (a value with
    /// spaces, which a selector can't name).
    pub fn has_value(&self, name: &str, value: &str) -> bool {
        self.values(name).iter().any(|(each, _)| each == value)
    }

    /// The tab the pill says is showing.
    pub fn showing(&self, tab: &str) -> bool {
        self.has(&format!("[data-home-tab={tab}][data-home-on=page]"))
    }
}
