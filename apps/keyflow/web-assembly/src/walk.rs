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
//!
//! With `KEYFLOW_WALK_WIDE` set the window has all an app gives it, and a
//! walk is one of four: anywhere with a MIDI keyboard and a printer, from
//! New chart and back to it empty, two people on one chart, the setlists.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, Once, PoisonError, mpsc};
use std::time::{Duration, Instant};

use dioxus::prelude::*;
use drive_access::{DocPath, DriveAccess as _, OrgId};
use drive_access_fake::FakeDrive;
use headless_window::{Headless, Modifiers};
use keyflow_pages::actions::{Action, SpaceId};
use keyflow_pages::chart::OpenChart;
use keyflow_pages::handout::{HandOut, Handed, Handing, HandsOut};
use keyflow_pages::keyboard_in::MidiKeys;
use keyflow_pages::playback::{Heard, Playback, Player};
use keyflow_pages::state::{Entry, Keyflow, Opener};
use keyflow_pages::supply::{MarksKept, Memory, Placer, Reader, Remembers, Supply};
use keyflow_pages::window::KeyflowWindow;
use launcher_model::editing::{NewSet, add_song, make};
use project_document::ProjectDocument;

use crate::sets::Sets;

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
    /// Someone else's edit of the `at`th line of the chart, there after
    /// `after` keys or moves of ours; `apart`: made before they had our last.
    Theirs {
        edit: String,
        at: usize,
        apart: bool,
        after: u32,
    },
    /// Everything exchanged: both copies, the page and the Text panel say the same.
    Together(u8),
    /// Undone to the chart as it opened, and done again to what it was.
    Back(u16),
    /// What a MIDI keyboard says.
    Midi(u8, u8, u8),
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
            Step::Theirs { edit, at, apart, after } => write!(f, "theirs {edit} {at} {apart} {after}"),
            Step::Together(n) => write!(f, "together {n}"),
            Step::Back(most) => write!(f, "back {most}"),
            Step::Midi(status, note, value) => write!(f, "midi {status} {note} {value}"),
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
            "theirs" => Step::Theirs {
                edit: word()?.to_owned(),
                at: word()?.parse().ok()?,
                apart: word()?.parse().ok()?,
                after: word()?.parse().ok()?,
            },
            "together" => Step::Together(rest.parse().ok()?),
            "back" => Step::Back(rest.parse().ok()?),
            "midi" => Step::Midi(word()?.parse().ok()?, word()?.parse().ok()?, word()?.parse().ok()?),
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

/// What someone else does to a line of the chart: takes it out, writes one
/// after it, writes another in its place, takes out all from it on, puts
/// the first line's words elsewhere.
const EDITS: [&str; 6] = ["cut", "add", "add", "change", "cut-on", "name"];

/// A walk of its own kind by its seed: anywhere, as ever; from New chart and
/// back; two people on one chart; the setlists. On the window with everything in it.
fn wide(seed: u64, count: usize) -> Vec<Step> {
    let mut dice = Dice(seed ^ 0xD1CE);
    let theirs = |dice: &mut Dice| Step::Theirs {
        edit: (*dice.one(&EDITS)).to_owned(),
        at: dice.below(40),
        apart: dice.below(3) == 0,
        after: u32::try_from(dice.below(8)).unwrap_or(0),
    };
    let set = |dice: &mut Dice| Step::Press {
        kind: "set".to_owned(),
        at: dice.below(80),
        held: 0,
        times: 1,
    };
    let kind = seed % 4;
    let mut wide = Vec::new();
    let (width, height) = *dice.one(&SIZES);
    if dice.below(2) == 0 || kind == 1 {
        let (width, height) = if kind == 1 && dice.below(2) == 0 {
            SIZES[1]
        } else {
            (width, height)
        };
        wide.push(Step::Size(width, height));
        wide.push(Step::Finger(width < 1000));
    }
    match kind {
        1 => wide.push(Step::Do(Action::NewChart.id())),
        3 => wide.push(Step::Do(Action::Space(SpaceId::Setlists).id())),
        _ => {}
    }
    for step in steps(seed, count) {
        match (kind, dice.below(12)) {
            (2, 0..=3) => wide.push(theirs(&mut dice)),
            (2, 4) => wide.push(Step::Together(0)),
            (3, 0..=5) => {
                if dice.below(5) == 0 {
                    wide.push(Step::Do(Action::Space(SpaceId::Setlists).id()));
                }
                wide.push(set(&mut dice));
                if dice.below(3) == 0 {
                    wide.push(Step::Type((*dice.one(&WORDS)).to_owned()));
                }
            }
            (0, 0) => wide.push(Step::Do(
                dice.one(&[
                    Action::Print,
                    Action::PrintParts,
                    Action::SaveFile,
                    Action::SaveAs(keyflow_export::Format::MusicXml),
                    Action::SaveAs(keyflow_export::Format::Midi),
                ])
                .id(),
            )),
            (0..=2, 5..=6) => {
                wide.push(Step::Key {
                    key: "n".to_owned(),
                    held: 0,
                });
                let first = u8::try_from(36 + dice.below(60)).unwrap_or(60);
                for more in 0..=u8::try_from(dice.below(3)).unwrap_or(0) {
                    wide.push(Step::Midi(0x90, first + more * 4, 90));
                }
                wide.push(Step::Wait(40));
                if dice.below(4) > 0 {
                    wide.push(Step::Midi(0xb0, 123, 0));
                }
            }
            (1, 7) => wide.push(Step::Back(400)),
            _ => {}
        }
        // On a new chart the walk stays on it.
        let leaves = |id: &str| {
            ["space.", "chart.new", "chart.next", "chart.previous", "chart.copy", "tab."]
                .iter()
                .any(|start| id.starts_with(start))
        };
        if !(kind == 1 && matches!(&step, Step::Do(id) if leaves(id))) {
            wide.push(step);
        }
    }
    match kind {
        1 => wide.push(Step::Back(400)),
        2 => wide.push(Step::Together(0)),
        _ => {}
    }
    wide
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
// layout:allow(static) the panic hook is the process's, and can be handed nothing
static PANICS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
/// How often a walk went back to the chart as it opened, and how many of
/// someone else's words came: that it did what it's for.
static UNDONE: AtomicU32 = AtomicU32::new(0);
static ARRIVED: AtomicU32 = AtomicU32::new(0);
/// One walk at a time: a panic is that walk's.
// layout:allow(static) guards PANICS, which is the process's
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

/// One chart open here, and someone else's copy of it.
struct Pair {
    ours: Arc<architect::Traced<ProjectDocument>>,
    theirs: ProjectDocument,
    /// Its text as it opened.
    opened: String,
    song: bool,
}

/// What `document` says the chart is.
fn text_in(document: &ProjectDocument, song: bool) -> String {
    let state = document.state();
    if song {
        session_chart::open(&state)
            .map(|chart| session_chart::text_of(&state, &chart))
            .unwrap_or_default()
    } else {
        state.chart.text.unwrap_or_default()
    }
}

impl Pair {
    fn opened(ours: Arc<architect::Traced<ProjectDocument>>, song: bool) -> Pair {
        let theirs = ProjectDocument::new(0x7E15);
        theirs.import_all(&[ours.0.missing_from(&theirs.version())]);
        let opened = text_in(&ours.0, song);
        Pair {
            ours,
            theirs,
            opened,
            song,
        }
    }

    fn hear_us(&self) {
        self.theirs.import_all(&[self.ours.0.missing_from(&self.theirs.version())]);
    }

    fn hear_them(&self) {
        self.ours.0.import_all(&[self.theirs.missing_from(&self.ours.0.version())]);
    }

    /// Their edit, as their own Keyflow makes it: what they wrote, if they did.
    fn edit(&self, edit: &str, at: usize, n: u32) -> Option<String> {
        let state = self.theirs.state();
        let text = text_in(&self.theirs, self.song);
        let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
        let at = at % lines.len().max(1);
        let words = format!("\"their{n}\" Am");
        // How many bars the section says it has, one fewer.
        let shorter = |lines: &mut Vec<String>| {
            let heading = lines[..at]
                .iter_mut()
                .rev()
                .find_map(|line| Some((line.split_once(' ')?.1.parse::<u32>().ok()?, line)));
            if let Some((bars, line)) = heading {
                *line = line.replacen(&bars.to_string(), &bars.saturating_sub(1).to_string(), 1);
            }
        };
        match edit {
            "cut" if self.song && at < lines.len() => {
                shorter(&mut lines);
                lines.remove(at);
            }
            "add" if self.song && at < lines.len() => lines[at] = format!("\"their{n}\" {}", lines[at]),
            "cut" if at < lines.len() => drop(lines.remove(at)),
            "change" if at < lines.len() => lines[at].clone_from(&words),
            "cut-on" => lines.truncate(at),
            "name" if !lines.is_empty() => lines[0] = format!("Their {n}"),
            _ => lines.insert((at + 1).min(lines.len()), words.clone()),
        }
        // A song writes the chord its own way, the cue as it is.
        let words = format!("\"their{n}\"");
        let text = lines.join("\n") + "\n";
        let actions = if self.song {
            let mut chart = OpenChart::of_song("Kept", state);
            chart.type_text(text);
            chart.take_actions()
        } else if text.trim().is_empty() {
            vec![project::ProjectAction::SongChart(song_chart::SongChartAction::ClearChart)]
        } else {
            vec![project::ProjectAction::SongChart(song_chart::SongChartAction::SetChart { text })]
        };
        let done = !actions.is_empty() && self.theirs.execute_all(&actions).is_ok();
        (done && text_in(&self.theirs, self.song).contains(&words)).then_some(words)
    }
}

/// What waits to happen while we're in the middle of something.
struct Coming {
    after: u32,
    edit: String,
    at: usize,
    apart: bool,
}

/// A printer and a disk that take everything, or nothing.
#[derive(Default)]
struct Paper(Cell<u32>);

impl Paper {
    fn handing(&self) -> Handing {
        self.0.set(self.0.get() + 1);
        let n = self.0.get();
        Box::pin(async move {
            futures_util::future::ready(()).await;
            match n % 3 {
                0 => Handed::Not("Not saved: no room".to_owned()),
                1 => Handed::Over,
                _ => Handed::Done("Saved".to_owned()),
            }
        })
    }
}

impl HandOut for Paper {
    fn print(&self, _title: &str, pages: Vec<String>, _beside: &str) -> Handing {
        assert!(pages.iter().all(|page| page.starts_with("<svg")), "a page that is none");
        self.handing()
    }
    fn save(&self, name: &str, _kind: &str, _bytes: &[u8], _beside: &str) -> Handing {
        assert!(!name.is_empty(), "a file with no name");
        self.handing()
    }
}

/// The account's Drive: two songs, a third with no project, and a set of them.
fn drive() -> (FakeDrive, OrgId) {
    let (drive, org) = (FakeDrive::new(), OrgId("band".to_owned()));
    drive.add_org(org.clone());
    let library = super::made_up();
    let session = |n: usize| {
        let text = library[n].text.clone();
        let made = keyflow_drive::new_song("Set song", |_| text.clone(), |_| false).expect("a song");
        session_text::to_text(&made.held.state)
    };
    for (path, text) in [
        (
            "Harbor/Harbor.song",
            "version 1\nid harbor\ntitle Harbor\nsession \".\"\n".to_owned(),
        ),
        ("Harbor/Harbor.session", session(2)),
        ("Boats/Boats.song", "version 1\nid boats\ntitle Boats\nsession \".\"\n".to_owned()),
        ("Boats/Boats.session", session(1)),
        ("Tide/Tide.song", "version 1\nid tide\ntitle Tide\nsession @none\n".to_owned()),
    ] {
        let path = DocPath::new(&format!("Studio/Songs/{path}")).expect("a path");
        drive.put(&org, &path, text.into_bytes());
    }
    let sets = pollster::block_on(super::sets::open(drive.clone(), org.clone())).expect("the setlists");
    let shelf = Sets::shelf(&sets);
    let new = NewSet {
        name: "Tuesday".to_owned(),
        ..NewSet::default()
    };
    let (id, actions) = make(&shelf.setlists, &new).expect("a set");
    Sets::change(&sets, actions).expect("made");
    for placed in shelf.library.songs() {
        let add = add_song(Sets::shelf(&sets).setlists.get(&id).expect("the set"), &placed.song);
        Sets::change(&sets, vec![add]).expect("added");
    }
    Sets::keep(&sets, Box::new(|_| {}));
    (drive, org)
}

thread_local! {
    /// The charts opened, by where each is kept.
    static PAIRS: RefCell<BTreeMap<String, Pair>> = RefCell::default();
    /// Each chart as it was last kept.
    static KEPT: RefCell<BTreeMap<String, Entry>> = RefCell::default();
    static KEYBOARD: RefCell<Option<mpsc::Sender<Vec<u8>>>> = const { RefCell::new(None) };
}

/// From this chart's number on, the window has everything an app gives it:
/// setlists, a MIDI keyboard, a printer, and charts read as they're opened.
const FULL: usize = 100;

/// The window as the web app opens it on an account, its Drive in memory.
#[component]
fn Whole(chart: usize) -> Element {
    let (drive, org) = use_hook(drive);
    let mut state = use_signal(|| None::<Keyflow>);
    let refused = use_callback(move |why: String| {
        if let Some(mut said) = state.peek().as_ref().map(|keyflow| keyflow.said) {
            said.set(Some(why));
        }
    });
    let looked = use_memo(move || state().is_some_and(|keyflow| keyflow.space() == SpaceId::Setlists));
    let reads = use_hook(|| {
        let device = kept_drive_access::memory::Memory::default();
        super::sets::reads(drive.clone(), org.clone(), device.clone(), None)
    });
    let today = use_hook(super::sets::today);
    let sets = super::sets::use_setlists(Some(reads), None, None, looked.into(), today, refused);
    let supply = use_hook(|| {
        let (says, played) = mpsc::channel();
        KEYBOARD.with(|keyboard| keyboard.replace(Some(says)));
        let read = move |entry: &Entry| -> keyflow_pages::supply::Reading {
            let kept = KEPT.with(|kept| kept.borrow().get(&entry.from).cloned());
            let (entry, drive, org) = (entry.clone(), drive.clone(), org.clone());
            Box::pin(async move {
                if let Some(kept) = kept {
                    return Ok(kept);
                }
                let path = DocPath::new(&entry.from).ok_or("no path")?;
                let read = drive.read(&org, &path).await.map_err(|why| why.to_string())?;
                let text = String::from_utf8(read).map_err(|why| why.to_string())?;
                let song = session_text::from_text(&text).map_err(|why| why.to_string())?;
                let text = session_chart::open(&song)
                    .map(|chart| session_chart::text_of(&song, &chart))
                    .unwrap_or_default();
                Ok(Entry {
                    text,
                    song: Some(Box::new(song)),
                    unread: false,
                    ..entry
                })
            })
        };
        Supply {
            sets: Some(sets),
            read: Some(Reader(Rc::new(read))),
            hand_out: Some(HandsOut(Rc::<Paper>::default())),
            keyboard: Some(MidiKeys(Rc::new(played))),
            ..bare_supply()
        }
    });
    let saved = |chart: OpenChart| {
        let entry = Entry {
            title: chart.title,
            from: chart.from.clone(),
            text: chart.text,
            song: chart.song,
            snippet: chart.snippet,
            unread: false,
        };
        KEPT.with(|kept| kept.borrow_mut().insert(chart.from, entry));
    };
    rsx! {
        Window { chart, supply, saved, ready: move |keyflow| state.set(Some(keyflow)) }
    }
}

#[component]
fn Root(chart: usize) -> Element {
    if chart >= FULL {
        rsx! { Whole { chart: chart - FULL } }
    } else {
        let supply = use_hook(bare_supply);
        rsx! { Window { chart, supply, saved: |_| {}, ready: |_| {} } }
    }
}

/// As a browser keeps a new chart: beside the others, numbered when its name is taken.
fn bare_supply() -> Supply {
    Supply {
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
    }
}

#[component]
fn Window(chart: usize, supply: Supply, saved: EventHandler<OpenChart>, ready: EventHandler<Keyflow>) -> Element {
    let library = use_hook(library);
    let open = library[chart % library.len()].clone();
    let player = use_hook(|| Player(Rc::<Silent>::default()));
    let opener = use_hook(|| {
        Opener(Rc::new(|entry: &Entry, _| {
            let (live, document) = super::live::held(entry)?;
            let pair = Pair::opened(document, entry.song.is_some());
            PAIRS.with(|pairs| pairs.borrow_mut().insert(entry.from.clone(), pair));
            Ok(live)
        }))
    });
    rsx! {
        KeyflowWindow {
            title: "Keyflow",
            library,
            open: Some(open),
            opener,
            player,
            supply,
            saved,
            ready: move |keyflow| {
                OPENED.with(|opened| opened.set(Some(keyflow)));
                ready.call(keyflow);
            },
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
    on: RefCell<Vec<String>>,
    coming: Vec<Coming>,
    /// How many edits someone else made.
    theirs: u32,
    /// What isn't as it should be: its kind, and what.
    wrong: Option<(&'static str, String)>,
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
            on: RefCell::default(),
            coming: Vec::new(),
            theirs: 0,
            wrong: None,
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
                    // What the setlists' pages have to press.
                    "set" => element.attrs.iter().any(|(name, _)| {
                        ["data-home-", "data-set-", "data-place"]
                            .iter()
                            .any(|start| name.starts_with(start))
                    }),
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

    /// A key or a move of ours is next: someone else's edit may come before it.
    fn tick(&mut self) -> f64 {
        self.now += 20.0;
        for coming in &mut self.coming {
            coming.after = coming.after.saturating_sub(1);
        }
        while let Some(due) = self.coming.iter().position(|coming| coming.after == 0) {
            let coming = self.coming.remove(due);
            self.arrive(&coming);
        }
        self.now
    }

    /// `run` on the pair of the chart shown.
    fn pair<T>(&mut self, run: impl FnOnce(&Pair) -> T) -> Option<T> {
        let keyflow = self.keyflow;
        let from = self.window.in_runtime(|| keyflow.chart.peek().from.clone());
        PAIRS.with(|pairs| pairs.borrow().get(&from).map(run))
    }

    /// Each bar of the chart shown, as its text says it; none: it doesn't read.
    fn bars(&mut self) -> Vec<(u32, String)> {
        let keyflow = self.keyflow;
        let text = self.window.in_runtime(|| keyflow.chart.peek().text.clone());
        let places = chart_document_text::places(&text).unwrap_or_default();
        let bars = places.iter().filter_map(|place| match place.what {
            chart_document_text::Placed::Bar { bar } => Some((bar, text.get(place.start..place.end)?.trim().to_owned())),
            _ => None,
        });
        bars.collect()
    }

    /// The one bar with exactly these words.
    fn says_once(&mut self, words: &str) -> bool {
        self.bars().iter().filter(|(_, each)| each == words).count() == 1
    }

    /// What the bar selected says, and whether no other says the same.
    fn selected_bar(&mut self) -> Option<(String, bool)> {
        use notation_view::gesture::Selected;
        let keyflow = self.keyflow;
        let (Selected::Bar(bar) | Selected::Beat { bar, .. }) = self.window.in_runtime(|| keyflow.page.peek().selected) else {
            return None;
        };
        let words = self.bars().into_iter().find_map(|(at, words)| (at == bar).then_some(words))?;
        let once = self.says_once(&words);
        Some((words, once))
    }

    /// Someone else's edit made, and here.
    fn arrive(&mut self, coming: &Coming) {
        self.theirs += 1;
        let n = self.theirs;
        let selected = self.selected_bar();
        let wrote = self
            .pair(|pair| {
                if !coming.apart {
                    pair.hear_us();
                }
                let wrote = pair.edit(&coming.edit, coming.at, n);
                pair.hear_them();
                wrote
            })
            .flatten();
        let keyflow = self.keyflow;
        // As the window does at its own pace, 20 times a second.
        self.window.in_runtime(|| keyflow.follow_arrived());
        ARRIVED.fetch_add(u32::from(wrote.is_some()), Ordering::Relaxed);
        if let Some(wrote) = wrote
            && let Some(text) = self.pair(|pair| text_in(&pair.ours.0, pair.song))
            && !text.contains(&wrote)
        {
            self.wrong
                .get_or_insert(("lost", format!("what they wrote is gone as it came: {wrote}\n{text}")));
        }
        // The page says what is selected as it draws; nothing else comes meanwhile.
        let waiting = std::mem::take(&mut self.coming);
        for _ in 0..2 {
            let now = self.tick();
            self.window.settle(now);
        }
        self.coming = waiting;
        if let Some((words, true)) = selected
            && self.says_once(&words)
            && let Some((now, _)) = self.selected_bar()
            && now != words
        {
            self.wrong
                .get_or_insert(("another-bar", format!("selected was {words}, now it is {now}")));
        }
    }

    /// Everything exchanged, both ways: the two copies, the page and the Text panel agree.
    fn together(&mut self) {
        for coming in std::mem::take(&mut self.coming) {
            self.arrive(&coming);
        }
        let keyflow = self.keyflow;
        self.window.in_runtime(|| {
            keyflow.flush_typed();
            keyflow.follow_arrived();
        });
        for _ in 0..3 {
            let now = self.tick();
            self.window.settle(now);
        }
        let both = self.pair(|pair| {
            pair.hear_us();
            pair.hear_them();
            (text_in(&pair.ours.0, pair.song), text_in(&pair.theirs, pair.song))
        });
        let Some((ours, theirs)) = both else { return };
        let (shown, unread, typed) = self.window.in_runtime(|| {
            keyflow.follow_arrived();
            let chart = keyflow.chart.peek();
            (chart.text.clone(), chart.untaken.is_some(), keyflow.editor.peek().doc.to_string())
        });
        let wrong = &mut self.wrong;
        let mut apart = |what: &str, one: &str, other: &str| {
            if one != other {
                wrong.get_or_insert(("apart", format!("{what}:\n--- one\n{one}\n--- the other\n{other}")));
            }
        };
        apart("ours and theirs", &ours, &theirs);
        if !unread {
            apart("the document and the chart", &ours, &shown);
        }
        // A panel not shown follows when it is.
        if self.window.find("[data-panel=text]").is_some() {
            apart("the chart and the Text panel", &shown, &typed);
        }
    }

    /// Undone as far as it goes, at most `most` steps, then done again.
    fn back(&mut self, most: u16) {
        let keyflow = self.keyflow;
        let (pen, unread) = self
            .window
            .in_runtime(|| (keyflow.pen.peek().is_some(), keyflow.chart.peek().untaken.is_some()));
        if pen || unread {
            return;
        }
        let mut run = |action: Action| {
            for _ in 0..most {
                let text = self.window.in_runtime(|| {
                    let mut said = keyflow.said;
                    said.set(None);
                    keyflow.run(action);
                    let refused = said.peek().is_some();
                    refused.then(|| keyflow.chart.peek().text.clone())
                });
                if text.is_some() {
                    return text;
                }
            }
            None
        };
        // Anything undone already is done again first.
        let Some(was) = run(Action::Redo) else { return };
        let Some(first) = run(Action::Undo) else { return };
        let Some(again) = run(Action::Redo) else { return };
        let Some(opened) = self.pair(|pair| pair.opened.clone()) else {
            return;
        };
        UNDONE.fetch_add(1, Ordering::Relaxed);
        // With someone else on it, it goes back to theirs.
        if self.theirs == 0 && first != opened {
            self.wrong = Some(("undo", format!("undone, it is\n{first}\n--- it opened as\n{opened}")));
        } else if again != was {
            self.wrong = Some(("redo", format!("done again, it is\n{again}\n--- it was\n{was}")));
        }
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
            Step::Theirs { edit, at, apart, after } => {
                let coming = Coming {
                    after: *after,
                    edit: edit.clone(),
                    at: *at,
                    apart: *apart,
                };
                if *after == 0 {
                    self.arrive(&coming);
                } else {
                    self.coming.push(coming);
                }
            }
            Step::Together(_) => self.together(),
            Step::Back(most) => self.back(*most),
            Step::Midi(status, note, value) => {
                // No keyboard in this window: nothing heard.
                let _ = KEYBOARD.with(|keyboard| keyboard.borrow().as_ref().map(|says| says.send(vec![*status, *note, *value])));
            }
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
                } else if let Some((kind, said)) = walker.wrong.take() {
                    fault(kind.to_owned(), format!("{step}: {said}"))
                } else if took
                    > SLOW
                        + match step {
                            Step::Wait(ms) => Duration::from_millis(*ms),
                            // Hundreds of steps, there and back.
                            Step::Back(_) => HUNG,
                            _ => Duration::ZERO,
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
    for step in [1, 2, 3, 4].into_iter().flat_map(|seed| wide(seed, 200)) {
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
        let full = std::env::var_os("KEYFLOW_WALK_WIDE").is_some();
        let chart = usize::try_from(seed).unwrap_or(0) % 7 + if full { FULL } else { 0 };
        let steps = if full { wide(seed, count) } else { steps(seed, count) };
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
    let (undone, arrived) = (UNDONE.load(Ordering::Relaxed), ARRIVED.load(Ordering::Relaxed));
    println!(
        "walked {walked} steps, to seed {seed}: {} faults ({undone} times back, {arrived} edits arrived)",
        found.len()
    );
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

/// Typed in the Text panel while two edits of someone else's come, before it and after it.
#[test]
fn what_someone_else_writes_while_text_is_typed_is_kept() {
    typed_while_they_write(0);
}

/// A song's chart is written whole: never as it had been before theirs.
#[test]
fn what_someone_else_writes_in_a_song_while_text_is_typed_is_kept() {
    typed_while_they_write(6);
}

#[track_caller]
fn typed_while_they_write(chart: usize) {
    let _alone = WALKING.lock().unwrap_or_else(PoisonError::into_inner);
    let typed = std::thread::Builder::new()
        .name("walk::typed".to_owned())
        .stack_size(16 << 20)
        .spawn(move || {
            let mut walker = Walker::new(chart);
            let keyflow = walker.keyflow;
            let mine = walker.window.in_runtime(|| {
                let had = keyflow.chart.peek().text.clone();
                let mine = had.replacen("5sus", "4", 1);
                assert_ne!(mine, had, "a line to type in");
                let mut editor = keyflow.editor;
                editor.set(chord_chart_view::view::editor_state::EditorState::new(mine.clone()));
                keyflow.type_in(mine.clone());
                mine
            });
            // Within the song's second section; after everything of the chart alone.
            let last = if chart == 6 { 28 } else { mine.lines().count() - 1 };
            let wrote = walker
                .pair(|pair| {
                    // The first bar's line, and one after ours.
                    let wrote = [pair.edit("add", 6, 1), pair.edit("add", last, 2)];
                    pair.hear_them();
                    wrote
                })
                .expect("its document");
            walker.together();
            assert_eq!(walker.wrong, None);
            let text = walker.window.in_runtime(|| keyflow.chart.peek().text.clone());
            for words in wrote {
                let words = words.expect("their edit reads");
                assert!(text.contains(&words), "chart {chart}: {words} is lost:\n{text}");
            }
            let suspended = |text: &str| text.matches("5sus").count();
            assert_eq!(suspended(&text), suspended(&mine), "chart {chart}: what was typed is lost:\n{text}");
        });
    typed.expect("a thread").join().expect("nothing lost");
}

/// The bars of a new chart after `mine` is typed at bar 3, their `text` of its
/// four bars coming before the last key of it.
#[track_caller]
fn typed_at_bar_three(select: &'static [(&'static str, Held)], last: &'static str, bars: &'static str) -> Vec<String> {
    let _alone = WALKING.lock().unwrap_or_else(PoisonError::into_inner);
    let typed = std::thread::Builder::new()
        .name("walk::bar".to_owned())
        .stack_size(16 << 20)
        .spawn(move || {
            let mut walker = Walker::new(4);
            let keyflow = walker.keyflow;
            let settle = |walker: &mut Walker| {
                for _ in 0..10 {
                    std::thread::sleep(Duration::from_millis(10));
                    let now = walker.tick();
                    walker.window.settle(now);
                }
            };
            // Four bars that can be told apart.
            walker.window.in_runtime(|| {
                let had = keyflow.chart.peek().text.clone();
                let text = had.replacen("r1\nr1\nr1\nr1", "C\nD\nE\nF", 1);
                assert_ne!(had, text);
                keyflow.change(|chart| chart.type_text(text));
            });
            settle(&mut walker);
            walker.window.in_runtime(|| {
                keyflow.page_takes_keys();
                let _ = keyflow.keys().select(notation_view::gesture::Selected::Beat { bar: 3, beat: 1 });
            });
            settle(&mut walker);
            for (key, held) in select {
                walker.key(key, *held);
            }
            settle(&mut walker);
            walker.pair(|pair| {
                pair.hear_us();
                let text = text_in(&pair.theirs, false);
                let from = text.find("VS 4").expect("its section");
                let text = format!("{}{bars}", &text[..from]);
                pair.theirs
                    .execute_all(&[project::ProjectAction::SongChart(song_chart::SongChartAction::SetChart { text })])
                    .expect("their edit");
                pair.hear_them();
            });
            walker.window.in_runtime(|| keyflow.follow_arrived());
            settle(&mut walker);
            walker.key(last, 0);
            settle(&mut walker);
            let text = walker.window.in_runtime(|| keyflow.chart.peek().text.clone());
            let from = text.find("VS").expect("its section");
            text[from..].lines().skip(1).map(str::to_owned).collect()
        });
    typed.expect("a thread").join().expect("typed")
}

/// Someone else adds or takes out a bar before the one a chord is being
/// typed on, or a note entered at: it goes where it was begun.
#[test]
fn what_is_typed_stays_at_its_bar_when_someone_else_moves_it() {
    const CHORD: &[(&str, Held)] = &[("k", 1), ("G", 2), ("m", 0)];
    assert_eq!(
        typed_at_bar_three(CHORD, "Enter", "VS 5\nA\nC\nD\nE\nF\n"),
        ["A", "C", "D", "Gm", "F"]
    );
    assert_eq!(typed_at_bar_three(CHORD, "Enter", "VS 3\nD\nE\nF\n"), ["D", "Gm", "F"]);
    // The bar itself taken out: nobody else's is written over.
    assert_eq!(typed_at_bar_three(CHORD, "Enter", "VS 3\nC\nD\nF\n"), ["C", "D", "F"]);
    let entered = typed_at_bar_three(&[("n", 0)], "g", "VS 5\nA\nC\nD\nE\nF\n");
    let at: Vec<usize> = (0..entered.len())
        .filter(|&bar| entered[bar].contains("m{") || entered[bar].contains("g"))
        .collect();
    assert_eq!(at, [3], "{entered:?}");
}

/// The set, the sheet or the row pressed went with its page, the keyboard with it.
#[test]
fn the_setlists_keep_the_keyboard() {
    replay(100, "size 844 390\ndo space.setlists\npress beside 3 0 1");
    replay(101, "do space.setlists\npress beside 2 0 1");
    replay(
        104,
        "do space.setlists\npress set 59 0 1\npress set 74 0 1\npress beside 3 0 1\npress set 50 0 1",
    );
    replay(101, "do space.setlists\npress set 63 0 1");
}

/// A panel opened with Chart setup up, and the keyboard out of its fields.
#[test]
fn a_panel_opened_over_chart_setup_leaves_the_keyboard_somewhere() {
    replay(104, "do chart.setup\nsize 844 390\ndo panel.inspector\nkey 0 Tab\ndo panel.text");
}

/// Chords, notes and words written on a new chart, all undone to the empty
/// chart and done again, on a phone and a desktop.
#[test]
fn a_new_chart_is_undone_to_nothing_and_done_again() {
    let written = "do chart.new\npress beat 0 0 1\nkey 1 k\ntype Dm\nkey 0 Enter\npress beat 5 0 1\nkey 1 k\ntype G7\nkey 0 Enter\n\
        press beat 9 0 1\nkey 0 n\ntype c4\nkey 0 Escape\ndo chart.add-bar\n";
    let before = UNDONE.load(Ordering::Relaxed);
    replay(100, &format!("{written}back 400"));
    replay(100, &format!("size 390 844\nfinger true\n{written}back 400"));
    assert!(UNDONE.load(Ordering::Relaxed) >= before + 2, "both went back");
}
