//! A random walk over the real window, with each chart's real document:
//! anything selected, chords, notes and words typed letter by letter, every
//! command and key, undo, the modes and the window's size, looking for a
//! panic, a step that takes over [`SLOW`], or the keyboard's focus lost.
//!
//! Each fault is cut down to its fewest steps and printed as text that
//! [`replay`] takes: a test of its own once it is fixed. A longer walk:
//!
//! ```sh
//! KEYFLOW_WALK_SECONDS=60 KEYFLOW_WALK_SEED=1000 \
//!   cargo test -p keyflow-web-assembly --lib walk::a_random_walk -- --nocapture
//! ```

use std::cell::Cell;
use std::collections::BTreeSet;
use std::fmt;
use std::rc::Rc;
use std::sync::{Arc, Mutex, Once, PoisonError, mpsc};
use std::time::{Duration, Instant};

use dioxus::prelude::*;
use headless_window::{Headless, Modifiers};
use keyflow_pages::actions::Action;
use keyflow_pages::playback::{Heard, Playback, Player};
use keyflow_pages::state::{Entry, Keyflow, Opener};
use keyflow_pages::supply::{MarksKept, Memory, Placer, Remembers, Supply};
use keyflow_pages::window::KeyflowWindow;

/// A step that takes longer has hung, as far as a person can tell.
const SLOW: Duration = Duration::from_secs(2);
/// A step that takes longer is never coming back.
const HUNG: Duration = Duration::from_secs(15);
/// How many steps one window is walked for.
const STEPS: usize = 150;

/// What's pressed on the page, by its `data-kind`.
const KINDS: [&str; 6] = ["beat", "chord", "note", "rest", "section", "bar"];
/// What's typed, letter by letter.
const WORDS: [&str; 38] = [
    "Dm",
    "C",
    "F#m7b5/C",
    "Cmaj7",
    "Bb",
    "N.C.",
    "Gsus4",
    "Am7/G",
    "4",
    "1",
    "6-",
    "b7",
    "5/7",
    "h",
    "Asdf",
    "D/",
    "/",
    "c4",
    "cdefgab",
    "a8 b",
    "r",
    "cresc.",
    "hel-lo",
    "love_",
    "don't stop",
    "{",
    "(",
    "|",
    "é",
    "%",
    "",
    "100",
    "0",
    "2.",
    "mf",
    "x32010",
    "G:maj7",
    "||:",
];
const KEYS: [&str; 22] = [
    "Enter",
    "Escape",
    "Tab",
    "Backspace",
    "Delete",
    "ArrowLeft",
    "ArrowRight",
    "ArrowUp",
    "ArrowDown",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "F2",
    "F3",
    "Insert",
    " ",
    "Enter",
    "Escape",
    "ArrowRight",
    "Tab",
    "Backspace",
];
const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz0123456789,.;:'[]/\\-=+*!@#$%^&()<>?|~`\"{}_";
const SIZES: [(u32, u32); 6] = [(1440, 900), (390, 844), (844, 390), (1024, 768), (700, 500), (320, 480)];

/// The keys held for a step: 1 Ctrl, 2 Shift, 4 Alt, 8 Cmd.
type Held = u8;

fn modifiers(held: Held) -> Modifiers {
    [Modifiers::CONTROL, Modifiers::SHIFT, Modifiers::ALT, Modifiers::META]
        .into_iter()
        .enumerate()
        .filter(|(bit, _)| held & (1 << bit) != 0)
        .fold(Modifiers::empty(), |all, (_, one)| all | one)
}

#[derive(Debug, Clone, PartialEq)]
enum Step {
    /// The `at`th thing of a kind (`any`: whatever the window has), pressed.
    Press {
        kind: String,
        at: usize,
        held: Held,
        times: u8,
    },
    /// Dragged from one thing to another.
    Drag {
        kind: String,
        from: usize,
        to: usize,
        held: Held,
    },
    Key {
        key: String,
        held: Held,
    },
    /// A held key repeating.
    Repeat {
        key: String,
        times: u8,
    },
    Type(String),
    Do(String),
    Size(u32, u32),
    Wheel {
        at: usize,
        lines: i32,
        held: Held,
    },
    /// Pressed by finger from here on, or by mouse.
    Finger(bool),
    /// Left alone, so what waits comes due.
    Wait(u64),
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Step::Press { kind, at, held, times } => write!(f, "press {kind} {at} {held} {times}"),
            Step::Drag { kind, from, to, held } => write!(f, "drag {kind} {from} {to} {held}"),
            Step::Key { key, held } => write!(f, "key {held} {key}"),
            Step::Repeat { key, times } => write!(f, "repeat {times} {key}"),
            Step::Type(words) => write!(f, "type {words}"),
            Step::Do(action) => write!(f, "do {action}"),
            Step::Size(width, height) => write!(f, "size {width} {height}"),
            Step::Wheel { at, lines, held } => write!(f, "wheel {at} {lines} {held}"),
            Step::Finger(finger) => write!(f, "finger {finger}"),
            Step::Wait(ms) => write!(f, "wait {ms}"),
        }
    }
}

impl Step {
    fn read(line: &str) -> Option<Step> {
        let (what, rest) = line.split_once(' ')?;
        let mut words = rest.split(' ');
        let mut word = || words.next();
        Some(match what {
            "press" => Step::Press {
                kind: word()?.to_owned(),
                at: word()?.parse().ok()?,
                held: word()?.parse().ok()?,
                times: word()?.parse().ok()?,
            },
            "drag" => Step::Drag {
                kind: word()?.to_owned(),
                from: word()?.parse().ok()?,
                to: word()?.parse().ok()?,
                held: word()?.parse().ok()?,
            },
            "key" => {
                let (held, key) = rest.split_once(' ')?;
                Step::Key {
                    key: key.to_owned(),
                    held: held.parse().ok()?,
                }
            }
            "repeat" => {
                let (times, key) = rest.split_once(' ')?;
                Step::Repeat {
                    key: key.to_owned(),
                    times: times.parse().ok()?,
                }
            }
            "type" => Step::Type(rest.to_owned()),
            "do" => Step::Do(rest.to_owned()),
            "size" => Step::Size(word()?.parse().ok()?, word()?.parse().ok()?),
            "wheel" => Step::Wheel {
                at: word()?.parse().ok()?,
                lines: word()?.parse().ok()?,
                held: word()?.parse().ok()?,
            },
            "finger" => Step::Finger(rest.parse().ok()?),
            "wait" => Step::Wait(rest.parse().ok()?),
            _ => return None,
        })
    }
}

/// Splitmix64: the same walk from the same seed on every machine.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, most: usize) -> usize {
        usize::try_from(self.roll() % most.max(1) as u64).unwrap_or(0)
    }

    fn one<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len())]
    }

    fn held(&mut self) -> Held {
        *self.one(&[0, 0, 0, 0, 0, 0, 1, 2, 2, 3, 4, 5, 6, 8])
    }
}

/// `count` steps from `seed`.
fn steps(seed: u64, count: usize) -> Vec<Step> {
    let mut dice = Dice(seed);
    let actions = Action::all();
    let mut steps = Vec::new();
    let press = |dice: &mut Dice, times| Step::Press {
        kind: (*dice.one(&KINDS)).to_owned(),
        at: dice.below(60),
        held: if times == 2 { 0 } else { *dice.one(&[0, 0, 0, 0, 1, 2]) },
        times,
    };
    while steps.len() < count {
        match dice.below(100) {
            // What a person does most: one thing selected, and typed at.
            0..=24 => {
                let times = if dice.below(4) == 0 { 2 } else { 1 };
                steps.push(press(&mut dice, times));
                match dice.below(4) {
                    0 => steps.push(Step::Key {
                        key: "k".to_owned(),
                        held: 1,
                    }),
                    1 => steps.push(Step::Do(dice.one(&actions).id())),
                    _ => {}
                }
                steps.push(Step::Type((*dice.one(&WORDS)).to_owned()));
                if dice.below(3) > 0 {
                    steps.push(Step::Key {
                        key: (*dice.one(&KEYS)).to_owned(),
                        held: 0,
                    });
                }
            }
            // One thing selected, and the palette's or the keypad's pressed on it.
            25..=34 => {
                steps.push(press(&mut dice, 1));
                for _ in 0..=dice.below(4) {
                    steps.push(Step::Press {
                        kind: "beside".to_owned(),
                        at: dice.below(200),
                        held: 0,
                        times: 1,
                    });
                }
            }
            35..=39 => steps.push(press(&mut dice, 1)),
            40..=44 => steps.push(Step::Press {
                kind: "any".to_owned(),
                at: dice.below(400),
                held: 0,
                times: 1,
            }),
            45..=49 => steps.push(Step::Drag {
                kind: (*dice.one(&KINDS)).to_owned(),
                from: dice.below(60),
                to: dice.below(60),
                held: *dice.one(&[0, 0, 1, 2, 4]),
            }),
            50..=59 => steps.push(Step::Key {
                key: (*dice.one(&KEYS)).to_owned(),
                held: dice.held(),
            }),
            60..=67 => {
                let letters: Vec<char> = LETTERS.chars().collect();
                steps.push(Step::Key {
                    key: dice.one(&letters).to_string(),
                    held: dice.held(),
                });
            }
            68..=82 => steps.push(Step::Do(dice.one(&actions).id())),
            83..=89 => {
                let undo = if dice.below(3) > 0 { Action::Undo } else { Action::Redo };
                for _ in 0..=dice.below(4) {
                    steps.push(Step::Do(undo.id()));
                }
            }
            90..=91 => steps.push(Step::Repeat {
                key: (*dice.one(&KEYS)).to_owned(),
                times: 12,
            }),
            92..=93 => {
                let (width, height) = *dice.one(&SIZES);
                steps.push(Step::Size(width, height));
                steps.push(Step::Finger(width < 1000));
            }
            94..=95 => steps.push(Step::Wheel {
                at: dice.below(60),
                lines: *dice.one(&[-3, 3, 20]),
                held: *dice.one(&[0, 1]),
            }),
            _ => steps.push(Step::Wait(*dice.one(&[40, 200]))),
        }
    }
    steps
}

/// What went wrong: the same fault has the same `key`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Fault {
    key: String,
    said: String,
    /// After which step, from 0.
    at: usize,
}

/// Every panic since the last look, the engraving's threads' too: where, and what it said.
static PANICS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
/// One walk at a time: a panic is that walk's.
static WALKING: Mutex<()> = Mutex::new(());

fn panics() -> Vec<(String, String)> {
    std::mem::take(&mut *PANICS.lock().unwrap_or_else(PoisonError::into_inner))
}

fn hear_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic| {
            // Another test's own, said as it always is.
            if std::thread::current().name().is_some_and(|name| name.contains("::")) {
                return before(panic);
            }
            let at = panic.location().map_or_else(String::new, |at| {
                let file = at.file();
                let from = file.rmatch_indices('/').nth(3).map_or(0, |(from, _)| from + 1);
                format!("{}:{}", &file[from..], at.line())
            });
            let said = panic
                .payload()
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.payload().downcast_ref::<&str>().map(|said| (*said).to_owned()))
                .unwrap_or_default();
            // The frames in this repository: who asked.
            let trace = std::backtrace::Backtrace::force_capture().to_string();
            let ours: Vec<&str> = trace
                .lines()
                .map(str::trim)
                .filter(|line| {
                    line.starts_with("at ") && (line.contains("/features/") || line.contains("/apps/")) && !line.contains("walk.rs")
                })
                .take(8)
                .collect();
            let mut heard = PANICS.lock().unwrap_or_else(PoisonError::into_inner);
            heard.push((at, format!("{said}\n    {}", ours.join("\n    "))));
        }));
    });
}

/// A piano that keeps time and makes no sound.
#[derive(Default)]
struct Silent(Cell<Option<(f64, Instant)>>);

impl Playback for Silent {
    fn follow(&self, _heard: &Heard) {}
    fn play(&self, seconds: f64) {
        self.0.set(Some((seconds, Instant::now())));
    }
    fn stop(&self) {
        self.0.set(None);
    }
    fn position(&self) -> Option<f64> {
        // Ten times as fast: a walk gets through the chart.
        self.0.get().map(|(from, since)| from + since.elapsed().as_secs_f64() * 10.0)
    }
    fn silent(&self) -> Option<String> {
        None
    }
    fn level(&self, _piano: f32) {}
}

/// What's chosen, as a device remembers it.
#[derive(Default)]
struct Chosen(std::cell::RefCell<std::collections::BTreeMap<String, String>>);

impl Remembers for Chosen {
    fn get(&self, what: &str) -> Option<String> {
        self.0.borrow().get(what).cloned()
    }
    fn set(&self, what: &str, value: &str) {
        self.0.borrow_mut().insert(what.to_owned(), value.to_owned());
    }
}

/// The made-up charts, then one empty, one new, one of odd meters and marks, and a song's.
fn library() -> Vec<Entry> {
    let mut library = super::made_up();
    let bare = |title: &str, text: &str| Entry {
        title: title.to_owned(),
        from: format!("{title}.kf"),
        text: text.to_owned(),
        song: None,
        snippet: false,
        unread: false,
    };
    library.push(bare("Empty", ""));
    library.push(bare("New", &format!("New\n{}", keyflow_pages::state::new_chart_text())));
    library.push(bare("Odd", ODD));
    // A song's: its chart is in tracks, regions and markers, written back at every edit.
    let first = library[0].text.clone();
    let song = keyflow_drive::new_song("Kept", |_| first.clone(), |_| false)
        .expect("a song")
        .held
        .state;
    let text = session_chart::open(&song)
        .map(|document| session_chart::text_of(&song, &document))
        .expect("its chart");
    library.push(Entry {
        song: Some(Box::new(song)),
        ..bare("Kept", &text)
    });
    library
}

const ODD: &str = "Odd\n#Ebm 132bpm 7/8\n\nIN 1\nEbm\n\nVS 4\n|: Ebm7b5/Db // Cb :| x3\n!T5/8 'Gb. .Abm r8\n<< Bbm7 ; m{ Bb:48 Db:4 Eb:4. } >>\n% \\fermata\n\nCH 2 #F\ndyn ff\nF#maj7 % \n";

#[component]
fn Root(chart: usize) -> Element {
    let library = use_hook(library);
    let open = library[chart % library.len()].clone();
    let player = use_hook(|| Player(Rc::<Silent>::default()));
    // As a browser keeps a new chart: beside the others, numbered when its name is taken.
    let supply = use_hook(|| Supply {
        place: Some(Placer(Rc::new(|library: &[Entry], name: &str| {
            let title = format!("{name} {}", library.len());
            Ok(Entry {
                text: format!("{title}\n{}", keyflow_pages::state::new_chart_text()),
                from: format!("{title}.kf"),
                title,
                song: None,
                snippet: false,
                unread: false,
            })
        }))),
        marks: Some(MarksKept(Rc::new(|_: &str, marks| Box::pin(async move { Ok(marks) })))),
        memory: Some(Memory(Rc::<Chosen>::default())),
        ..Supply::default()
    });
    let opener = use_hook(|| Opener(Rc::new(super::live::live)));
    rsx! {
        KeyflowWindow {
            title: "Keyflow",
            library,
            open: Some(open),
            opener,
            player,
            supply,
            saved: |_| {},
            ready: move |keyflow| OPENED.with(|opened| opened.set(Some(keyflow))),
        }
    }
}

thread_local! {
    static OPENED: Cell<Option<Keyflow>> = const { Cell::new(None) };
}

struct Walker {
    window: Headless,
    keyflow: Keyflow,
    now: f64,
    /// What the pointer was put on, step by step.
    on: std::cell::RefCell<Vec<String>>,
}

impl Walker {
    fn new(chart: usize) -> Walker {
        let mut window = Headless::new(VirtualDom::new_with_props(Root, RootProps { chart }), SIZES[0], 0.0);
        let began = Instant::now();
        while window.find("[data-kind=beat]").is_none() && began.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
            window.settle(0.0);
        }
        let keyflow = OPENED.with(Cell::get).expect("the window told its state");
        Walker {
            window,
            keyflow,
            now: 0.0,
            on: std::cell::RefCell::default(),
        }
    }

    /// The middle of the `at`th thing of `kind` to be seen, round the end.
    fn spot(&self, kind: &str, at: usize) -> Option<(f32, f32)> {
        let tree = self.window.tree();
        let (width, height) = self.window.size();
        let middle = |(x, y, w, h): (f32, f32, f32, f32)| (x + w / 2.0, y + h / 2.0);
        let seen: Vec<_> = tree
            .elements
            .iter()
            .filter(|element| element.shown.2 >= 1.0 && element.shown.3 >= 1.0)
            // Scrolled out of the window, nobody can press it.
            .filter(|element| {
                let (x, y) = middle(element.shown);
                (0.0..width as f32).contains(&x) && (0.0..height as f32).contains(&y)
            })
            .filter(|element| {
                match kind {
                    "any" => !element.attrs.is_empty(),
                    // One of them by its name.
                    named if named.starts_with('=') => {
                        element.text == named[1..] || element.attrs.iter().any(|(_, value)| value == &named[1..])
                    }
                    // The palette's cells, a keypad's keys, a menu's rows, any button.
                    "beside" => {
                        element.tag == "button"
                            || ["data-touch-key", "data-tool", "data-menu-row", "data-phone"]
                                .iter()
                                .any(|name| element.attr(name).is_some())
                            || element.attr("role") == Some("button")
                    }
                    kind => element.attr("data-kind") == Some(kind),
                }
            })
            .collect();
        let on = seen.get(at.checked_rem(seen.len())?)?;
        self.on.borrow_mut().push(format!("{:?} {}", on.attrs, on.text));
        Some(middle(on.shown))
    }

    fn tick(&mut self) -> f64 {
        self.now += 20.0;
        self.now
    }

    fn key(&mut self, key: &str, held: Held) {
        let now = self.tick();
        self.window.hold(modifiers(held));
        self.window.key(key, now);
        self.window.hold(Modifiers::empty());
    }

    fn take(&mut self, step: &Step) {
        let now = self.tick();
        match step {
            Step::Press { kind, at, held, times } => {
                let Some(at) = self.spot(kind, *at) else { return };
                self.window.hold(modifiers(*held));
                self.window.move_to(at, false, now);
                for _ in 0..*times {
                    self.window.down(at, now);
                    self.window.up(at, now);
                }
                self.window.hold(Modifiers::empty());
            }
            Step::Drag { kind, from, to, held } => {
                let (Some(from), Some(to)) = (self.spot(kind, *from), self.spot(kind, *to)) else {
                    return;
                };
                self.window.hold(modifiers(*held));
                self.window.down(from, now);
                for along in [0.1, 0.5, 1.0] {
                    let now = self.tick();
                    self.window
                        .move_to((from.0 + (to.0 - from.0) * along, from.1 + (to.1 - from.1) * along), true, now);
                }
                let now = self.tick();
                self.window.up(to, now);
                self.window.hold(Modifiers::empty());
            }
            Step::Key { key, held } => self.key(key, *held),
            Step::Repeat { key, times } => {
                for _ in 0..*times {
                    let now = self.tick();
                    self.window.key_repeat(key, now);
                }
                let now = self.tick();
                self.window.key_up(key, now);
            }
            Step::Type(words) => {
                for letter in words.chars() {
                    self.key(&letter.to_string(), if letter.is_uppercase() { 2 } else { 0 });
                }
            }
            Step::Do(id) => {
                let action = Action::named(id).unwrap_or_else(|| panic!("no action is called {id}"));
                let keyflow = self.keyflow;
                self.window.in_runtime(|| keyflow.run(action));
            }
            Step::Size(width, height) => {
                self.window.resize((*width, *height), now);
                let keyflow = self.keyflow;
                let (width, height) = (f64::from(*width), f64::from(*height));
                self.window.in_runtime(|| keyflow.measured(width, height));
                // A few frames, sooner than anyone presses: for the first, what's
                // under a point is still found by the size before.
                for _ in 0..5 {
                    std::thread::sleep(Duration::from_millis(16));
                    let now = self.tick();
                    self.window.settle(now);
                }
            }
            Step::Wheel { at, lines, held } => {
                let Some(at) = self.spot("beat", *at) else { return };
                self.window.hold(modifiers(*held));
                self.window.wheel(at, f64::from(*lines), now);
                self.window.hold(Modifiers::empty());
            }
            Step::Finger(finger) => self.window.by_finger(*finger),
            Step::Wait(ms) => std::thread::sleep(Duration::from_millis(*ms)),
        }
        // The page drawn on its own thread comes in, and the frame is made.
        std::thread::sleep(Duration::from_millis(2));
        let now = self.tick();
        self.window.settle(now);
        self.window.frame_cost(now);
    }

    /// What has the keyboard, outwards.
    fn keyboard(&self) -> String {
        let document = self.window.document();
        let document = document.borrow();
        let mut at = document.get_focussed_node_id();
        let mut said = Vec::new();
        while let Some(node) = at.and_then(|at| document.get_node(at)) {
            let data = node
                .attrs()
                .into_iter()
                .flatten()
                .filter(|attr| attr.name.local.starts_with("data-"));
            said.extend(data.map(|attr| format!("{}={}", attr.name.local, attr.value)));
            at = node.parent;
        }
        said.truncate(4);
        said.join(" < ")
    }

    /// Whether keys go to something in the window.
    fn focused(&self) -> bool {
        let document = self.window.document();
        let document = document.borrow();
        let mut at = document.get_focussed_node_id();
        while let Some(node) = at.and_then(|at| document.get_node(at)) {
            if node
                .attrs()
                .is_some_and(|attrs| attrs.iter().any(|attr| &*attr.name.local == "data-keyflow-window"))
            {
                return true;
            }
            at = node.parent;
        }
        false
    }
}

/// The last few of `pressed`.
fn last(pressed: &[String]) -> String {
    pressed[pressed.len().saturating_sub(4)..].join("\n    then ")
}

/// The first fault walking `steps` on a window of its own, if any.
fn walk(chart: usize, steps: &[Step]) -> Option<Fault> {
    let (tell, told) = mpsc::channel();
    // None until the window has opened: a busy computer takes its time over that.
    let doing: Arc<Mutex<Option<(usize, Instant)>>> = Arc::default();
    let (steps_there, doing_there) = (steps.to_vec(), doing.clone());
    panics();
    let say = std::env::var_os("KEYFLOW_WALK_REPLAY").is_some();
    let walked = std::thread::Builder::new()
        .name("walk".to_owned())
        .stack_size(16 << 20)
        .spawn(move || {
            let mut walker = Walker::new(chart);
            let mut focused = walker.focused();
            for (at, step) in steps_there.iter().enumerate() {
                let began = Instant::now();
                *doing_there.lock().unwrap_or_else(PoisonError::into_inner) = Some((at, began));
                walker.take(step);
                let took = began.elapsed();
                if say {
                    println!(
                        "{step}: {took:?}, last pressed {}, the keyboard on: {}",
                        last(&walker.on.borrow()).lines().last().unwrap_or_default().trim(),
                        walker.keyboard()
                    );
                }
                let fault = |key: String, said: String| Some(Fault { key, said, at });
                let fault = if let Some((place, said)) = panics().into_iter().next() {
                    fault(place, said)
                } else if took
                    > SLOW
                        + if let Step::Wait(ms) = step {
                            Duration::from_millis(*ms)
                        } else {
                            Duration::ZERO
                        }
                {
                    fault("slow".to_owned(), format!("{step} took {took:?}"))
                } else {
                    // What gives it back may take a frame or two.
                    for _ in 0..20 {
                        if walker.focused() || !focused {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(5));
                        let now = walker.tick();
                        walker.window.settle(now);
                    }
                    let now = walker.focused();
                    let lost = std::mem::replace(&mut focused, now) && !now;
                    lost.then(|| {
                        fault(
                            format!(
                                "focus:{}",
                                step.to_string().split_once(' ').map_or_else(String::new, |(what, rest)| format!(
                                    "{what}-{}",
                                    rest.trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ')
                                        .split(' ')
                                        .next()
                                        .unwrap_or_default()
                                ))
                            ),
                            format!("the keyboard goes nowhere after {step}\n    pressed {}", last(&walker.on.borrow())),
                        )
                    })
                    .flatten()
                };
                if fault.is_some() {
                    let _ = tell.send(fault);
                    return;
                }
            }
            let _ = tell.send(None);
        });
    let _walked = walked.expect("a thread");
    loop {
        match told.recv_timeout(Duration::from_millis(200)) {
            Ok(fault) => return fault,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let at = doing.lock().unwrap_or_else(PoisonError::into_inner).map_or(0, |(at, _)| at);
                let (key, said) = panics().into_iter().next().unwrap_or_default();
                return Some(Fault { key, said, at });
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Some((at, since)) = *doing.lock().unwrap_or_else(PoisonError::into_inner)
                    && since.elapsed() > HUNG
                {
                    return Some(Fault {
                        key: "hung".to_owned(),
                        said: format!("{} never ended", steps.get(at).map_or_else(String::new, ToString::to_string)),
                        at,
                    });
                }
            }
        }
    }
}

/// The fewest of `steps` that still end in `fault`, looked for until `until`.
fn fewest(chart: usize, mut steps: Vec<Step>, fault: &Fault, until: Instant) -> Vec<Step> {
    steps.truncate(fault.at + 1);
    let mut size = (steps.len() / 2).max(1);
    loop {
        let (mut from, mut cut) = (0, false);
        while from < steps.len() {
            if Instant::now() > until {
                return steps;
            }
            let mut fewer = steps.clone();
            fewer.drain(from..(from + size).min(steps.len()));
            match walk(chart, &fewer).filter(|found| found.key == fault.key) {
                Some(found) => {
                    fewer.truncate(found.at + 1);
                    steps = fewer;
                    cut = true;
                }
                None => from += size,
            }
        }
        if size == 1 && !cut {
            return steps;
        }
        size = (size / 2).max(1);
    }
}

/// The steps written in `lines`, walked on the made-up chart `chart`: no fault.
#[track_caller]
fn replay(chart: usize, lines: &str) {
    let steps: Vec<Step> = lines
        .lines()
        .map(str::trim_start)
        .filter(|line| !line.is_empty())
        .map(|line| Step::read(line).unwrap_or_else(|| panic!("not a step: {line}")))
        .collect();
    let _alone = WALKING.lock().unwrap_or_else(PoisonError::into_inner);
    hear_panics();
    let fault = walk(chart, &steps);
    assert!(fault.is_none(), "{fault:?}");
}

/// The steps in `KEYFLOW_WALK_REPLAY` (a file; its first line the chart), when it's set.
#[test]
fn the_steps_in_a_file() {
    let Ok(file) = std::env::var("KEYFLOW_WALK_REPLAY") else { return };
    let text = std::fs::read_to_string(file).expect("the file");
    let (chart, steps) = text.split_once('\n').expect("the chart, then the steps");
    replay(chart.trim().parse().expect("a number"), steps);
}

#[test]
fn a_step_is_read_as_it_is_written() {
    for step in steps(7, 400) {
        assert_eq!(Step::read(&step.to_string()), Some(step));
    }
}

#[test]
fn a_random_walk_finds_no_fault() {
    let number = |name: &str| std::env::var(name).ok().and_then(|value| value.parse::<u64>().ok());
    let seconds = number("KEYFLOW_WALK_SECONDS");
    let mut seed = number("KEYFLOW_WALK_SEED").unwrap_or(1);
    // Without a time asked for: one short walk, the same each time.
    let count = if seconds.is_some() { STEPS } else { 60 };
    let _alone = WALKING.lock().unwrap_or_else(PoisonError::into_inner);
    hear_panics();
    let until = Instant::now() + Duration::from_secs(seconds.unwrap_or(0));
    let (mut found, mut walked) = (BTreeSet::new(), 0);
    loop {
        let chart = usize::try_from(seed).unwrap_or(0);
        let steps = steps(seed, count);
        walked += steps.len();
        if let Some(fault) = walk(chart, &steps)
            // Slow once is the computer; slow twice in the same place is Keyflow.
            && (fault.key != "slow" || walk(chart, &steps[..=fault.at]).is_some_and(|again| again.key == "slow"))
            && found.insert(fault.key.clone())
        {
            let least = fewest(chart, steps, &fault, Instant::now() + Duration::from_secs(40));
            let lines: Vec<String> = least.iter().map(ToString::to_string).collect();
            println!(
                "FAULT {} (seed {seed}, chart {chart})\n    {}\n  STEPS\n    {}\n  END",
                fault.key,
                fault.said,
                lines.join("\n    ")
            );
        }
        seed += 1;
        if Instant::now() >= until {
            break;
        }
    }
    println!("walked {walked} steps, to seed {seed}: {} faults", found.len());
    assert!(found.is_empty(), "{found:?}");
}

/// The count-in's slashes are in no bar: one pressed took bar 0 for a bar.
#[test]
fn a_note_of_the_count_in_pressed_then_typed_on() {
    replay(2, "press note 1 0 1\ntype Am7/G");
    replay(0, "press note 3 0 1\ntype D/");
}

/// What had the keyboard went with the page, its panel, or the field a phone types in.
#[test]
fn the_window_keeps_the_keyboard() {
    replay(0, "do space.home\nkey 0 ArrowDown\ndo space.chart");
    replay(0, "size 320 480\nkey 1 ArrowLeft\ntype cresc.\nkey 4 Escape");
    replay(2, "size 844 390\ntype mf\nkey 1 k\nkey 0 Enter");
    replay(0, "do window.help\npress section 33 0 1");
    // The meter, typed in the control bar; the text, as the window is made another size.
    replay(0, "press any 15 0 1\nrepeat 12 Enter");
    replay(0, "key 0 Tab\nsize 1024 768");
    // The sheet a chart is pasted in: Import with nothing there, and a command run over it.
    replay(
        0,
        "size 390 844\npress =space.home 0 0 1\npress =chart.paste 0 0 1\npress =Import 0 0 1\ntype C",
    );
    replay(
        0,
        "size 390 844\npress =space.home 0 0 1\npress =chart.paste 0 0 1\ntype C\ndo chart.copy\ntype D\nkey 0 Escape",
    );
    // Words written on the page with the pen, left and kept.
    replay(0, "do view.annotate\npress =words 0 0 1\npress beat 5 0 1\ntype mf\nkey 0 Escape");
    replay(0, "do view.annotate\npress =words 0 0 1\npress beat 5 0 1\ntype mf\nkey 0 Enter");
    // One sheet opened over another, and pressed away.
    replay(0, "do chart.new\ndo chart.transpose-to\npress =note.32nd 0 0 1");
    replay(0, "do chart.transpose-to\ndo chart.copy\nkey 0 Escape");
    replay(0, "size 700 500\nkey 0 ArrowRight\ndo note.eighth\ndo chart.copy\nkey 0 Escape");
}

/// Any letter a keyboard has is typed where a chord goes.
#[test]
fn an_accented_letter_typed_for_a_chord() {
    replay(1, "press beat 43 0 1\nkey 1 k\ntype éa\nkey 0 Enter\ntype é1\nkey 0 Escape");
    replay(
        1,
        "size 390 844\ntype N.C.\npress section 59 1 1\nkey 1 k\ntype é\npress beat 43 0 1",
    );
}
