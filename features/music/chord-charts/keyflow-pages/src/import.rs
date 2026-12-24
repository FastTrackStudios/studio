//! Home's Import: charts brought in from files. The Import button picks one
//! or more, and files dropped on Home are the same. Each is read by
//! `keyflow-import` (`.kf`, ChordPro, MusicXML, iReal Pro, chord sheets, MIDI), kept as a song by the app
//! ([`Supply::take`]) the way New chart is, saved by itself, and listed on Home.
//! One file opens; several stay on Home, which says how many came in, which
//! didn't and why, and for each what the file had that the chart has no place for.
//!
//! The reading and keeping are [`Keyflow::import_bytes`], plain values in and
//! out; the picking, dropping and reporting are the components below.

use app_frame::look::{DIM, FAINT, INK, RIM};
use dioxus::html::HasFileData as _;
use dioxus::prelude::*;
use keyflow_import::{ACCEPT, Format};

use crate::chart::OpenChart;
use crate::parts::{ACCENT, ON_ACCENT};
use crate::state::{Entry, Keyflow};
use crate::supply::{Brought, Taken};

/// The most files one pick or drop brings in.
pub const MOST_FILES: usize = 100;

/// A chart that came in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Came {
    /// The file it came from.
    pub file: String,
    /// What it's called in the library.
    pub title: String,
    /// Where it's kept (its entry's `from`).
    pub from: String,
    /// What the file had that isn't in the chart, in plain words.
    pub losses: Vec<String>,
    /// How the chart was written, where that isn't how the file had it.
    pub notes: Vec<String>,
}

/// A file that didn't come in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    pub file: String,
    pub why: String,
}

/// What the last Import did, for Home to say.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Imports {
    /// Files not read yet.
    pub waiting: usize,
    pub came: Vec<Came>,
    pub failed: Vec<Failed>,
    /// A line of its own: why nothing was imported.
    pub said: Option<String>,
    /// Counts the picks, so the file input is made again for each (a browser
    /// doesn't say a file picked twice in a row was picked again).
    pub round: u32,
}

impl Imports {
    /// Nothing to say.
    #[must_use]
    pub fn is_quiet(&self) -> bool {
        self.waiting == 0 && self.came.is_empty() && self.failed.is_empty() && self.said.is_none()
    }

    /// The headline: how many came in, and how many didn't.
    #[must_use]
    pub fn headline(&self) -> String {
        if self.waiting > 0 {
            let done = self.came.len() + self.failed.len();
            return format!("Importing… {done} of {}", done + self.waiting);
        }
        let (came, failed) = (self.came.len(), self.failed.len());
        match (came, failed) {
            (0, 0) => String::new(),
            (1, 0) => format!("Imported {}", self.came[0].title),
            (n, 0) => format!("{n} charts came in"),
            (0, 1) => "1 file didn't come in".to_owned(),
            (0, n) => format!("{n} files didn't come in"),
            (1, 1) => "1 chart came in, 1 file didn't".to_owned(),
            (n, 1) => format!("{n} charts came in, 1 file didn't"),
            (1, m) => format!("1 chart came in, {m} files didn't"),
            (n, m) => format!("{n} charts came in, {m} files didn't"),
        }
    }
}

impl Keyflow {
    /// The file called `name` with `bytes`, read as a chart and kept as a song
    /// the way a new chart is (saved by itself, listed in the library, not
    /// opened). Why it didn't come in, when it didn't: nothing is changed.
    ///
    /// # Errors
    ///
    /// The file isn't one that reads, or the app refused to keep it.
    pub fn import_bytes(self, name: &str, bytes: &[u8]) -> Result<Came, String> {
        self.bring(name, keyflow_import::import(name, bytes))
    }

    /// Text pasted (a chord sheet, an iReal Pro link), read as a chart and kept
    /// as [`Keyflow::import_bytes`] keeps a file.
    ///
    /// # Errors
    ///
    /// The text isn't a chart, or the app refused to keep it.
    pub fn import_text(self, text: &str) -> Result<Came, String> {
        self.bring("what you pasted", keyflow_import::import_text(text))
    }

    /// A chart read out of `name`, kept.
    fn bring(self, name: &str, read: Result<keyflow_import::Imported, keyflow_import::Refused>) -> Result<Came, String> {
        let read = read.map_err(|why| why.to_string())?;
        let brought = Brought {
            title: read.title.clone(),
            text: read.text.clone(),
        };
        let crate::supply::Taken { entry, lost, notes: kept } = self.keep(&brought)?;
        let mut notes = read.notes;
        if entry.title != read.title {
            notes.push(format!(
                "A song called “{}” was already there: this one is “{}”, and nothing was overwritten",
                read.title, entry.title
            ));
        }
        notes.extend(kept);
        let mut losses = read.losses;
        losses.extend(lost);
        Ok(Came {
            file: name.to_owned(),
            title: entry.title,
            from: entry.from,
            losses,
            notes,
        })
    }

    /// `brought` kept as a chart of its own the way a new one is: named by a
    /// name nothing has, saved by itself, listed in the library, not opened.
    fn keep(self, brought: &Brought) -> Result<Taken, String> {
        let take = self.supply.peek().as_ref().and_then(|supply| supply.take.clone());
        let taken = match take {
            Some(take) => (take.0)(&self.library.peek(), brought)?,
            None => Taken {
                entry: self.place_beside(&brought.title, &|_| brought.text.clone())?,
                lost: Vec::new(),
                notes: Vec::new(),
            },
        };
        let entry = &taken.entry;
        if let Some(saved) = self.saved {
            saved.call(OpenChart {
                revision: 1,
                ..entry.opened()
            });
        }
        // A library whose charts are read when they're opened lists this one so too: opened
        // again it is read as kept, not as it began.
        let reads = self.supply.peek().as_ref().is_some_and(|supply| supply.read.is_some());
        let listed = if reads {
            Entry {
                text: String::new(),
                song: None,
                unread: true,
                ..entry.clone()
            }
        } else {
            entry.clone()
        };
        let mut library = self.library;
        library.write().push(listed);
        Ok(taken)
    }

    /// Why the open chart can't be copied, if it can't.
    pub(crate) fn copy_blocked(self) -> Option<String> {
        let blocked = self.supply.peek().as_ref().is_some_and(|supply| supply.import_blocked.is_some());
        blocked.then(|| "A copy can't be kept here yet: sign in, or try again once your songs are listed".to_owned())
    }

    /// The open chart kept again as a chart of its own called `name`, and
    /// opened; the one it's a copy of stays as it is. What a copy leaves
    /// behind (the song's recording, what its chart can't hold) is said.
    ///
    /// # Errors
    ///
    /// The chart doesn't read as it is, or there is nowhere to keep it.
    pub fn copy_chart(self, name: &str) -> Result<(), String> {
        if let Some(why) = self.copy_blocked() {
            return Err(why);
        }
        let (text, plays) = {
            let chart = self.chart.peek();
            let plays = crate::playback::heard(&chart).is_ok_and(|heard| !heard.references.is_empty());
            (chart_editing::retitled(&chart.text, name).map_err(|why| why.to_string())?, plays)
        };
        let taken = self.keep(&Brought {
            title: name.to_owned(),
            text,
        })?;
        self.open(&taken.entry);
        let mut said = vec![format!("Copied as {}", taken.entry.title)];
        if plays {
            said.push("the recording stays with the song it was copied from".to_owned());
        }
        said.extend(taken.lost.into_iter().map(|lost| format!("not copied: {lost}")));
        let mut note = self.note;
        note.set(Some(said.join("; ")));
        Ok(())
    }

    /// The files picked or dropped, read one at a time and reported on Home.
    /// One file that comes in is opened; several stay on Home.
    pub fn import_files(self, files: Vec<dioxus::html::FileData>) {
        let mut imports = self.imports;
        let round = imports.peek().round + 1;
        if files.is_empty() || self.import_is_blocked() {
            return;
        }
        self.go_home();
        let one = files.len() == 1;
        let (taken, left): (Vec<_>, Vec<_>) = {
            let mut files = files;
            let left = files.split_off(files.len().min(MOST_FILES));
            (files, left)
        };
        imports.set(Imports {
            waiting: taken.len(),
            round,
            ..Imports::default()
        });
        dioxus::core::spawn_forever(async move {
            for file in taken {
                let name = file.name();
                let result = match Format::of(&name) {
                    // Told before it is read: what's far over its limit isn't read into memory.
                    Some(format) if file.size() > format.limit() as u64 => Err(too_big(format, file.size())),
                    _ => match file.read_bytes().await {
                        Ok(bytes) => self.import_bytes(&name, &bytes),
                        Err(why) => Err(format!("it couldn't be read: {why}")),
                    },
                };
                let mut report = imports.write();
                report.waiting = report.waiting.saturating_sub(1);
                match result {
                    Ok(came) => report.came.push(came),
                    Err(why) => report.failed.push(Failed { file: name, why }),
                }
            }
            if !left.is_empty() {
                let mut report = imports.write();
                report.failed.push(Failed {
                    file: format!("{} more files", left.len()),
                    why: format!("{MOST_FILES} files are brought in at a time: pick the rest again"),
                });
            }
            // One file picked, and it came in: it opens.
            let opens = {
                let report = imports.peek();
                (one && report.failed.is_empty()).then(|| report.came.first().cloned()).flatten()
            };
            if let Some(came) = opens {
                self.open_brought(&came);
            }
        });
    }

    /// Files the app was handed already read (by its system, or by its own
    /// picker), brought in and reported on Home as picked ones are: one that
    /// comes in is opened.
    pub fn import_read(self, files: Vec<(String, Result<Vec<u8>, String>)>) {
        if files.is_empty() || self.import_is_blocked() {
            return;
        }
        let one = files.len() == 1;
        let mut imports = self.imports;
        let mut report = Imports {
            round: imports.peek().round + 1,
            ..Imports::default()
        };
        for (file, read) in files {
            match read.and_then(|bytes| self.import_bytes(&file, &bytes)) {
                Ok(came) => report.came.push(came),
                Err(why) => report.failed.push(Failed { file, why }),
            }
        }
        self.go_home();
        let opens = one.then(|| report.came.first().cloned()).flatten();
        imports.set(report);
        if let Some(came) = opens {
            self.open_brought(&came);
        }
    }

    /// Text pasted on Home, brought in as one file is: opened when it reads, and
    /// said on Home either way.
    pub fn paste(self, text: &str) {
        if self.import_is_blocked() {
            return;
        }
        let mut imports = self.imports;
        let round = imports.peek().round + 1;
        let mut report = Imports {
            round,
            ..Imports::default()
        };
        let result = self.import_text(text);
        match &result {
            Ok(came) => report.came.push(came.clone()),
            Err(why) => report.failed.push(Failed {
                file: "What you pasted".to_owned(),
                why: why.clone(),
            }),
        }
        self.go_home();
        imports.set(report);
        if let Ok(came) = result {
            self.open_brought(&came);
        }
    }

    /// Whether nothing can be kept here; Home says why.
    fn import_is_blocked(self) -> bool {
        let blocked = self.supply.peek().as_ref().and_then(|supply| supply.import_blocked.clone());
        let mut imports = self.imports;
        let round = imports.peek().round + 1;
        let is = blocked.is_some();
        if is {
            imports.set(Imports {
                said: blocked,
                round,
                ..Imports::default()
            });
        }
        is
    }

    /// The one chart that came in, opened, and what it left behind said.
    fn open_brought(self, came: &Came) {
        let entry = self.library.peek().iter().find(|entry| entry.from == came.from).cloned();
        let Some(entry) = entry else { return };
        self.open(&entry);
        if !came.losses.is_empty() {
            let mut note = self.note;
            note.set(Some(format!(
                "Imported {}. {} not brought over: see Home",
                came.title,
                plural(came.losses.len(), "thing was", "things were")
            )));
        }
    }

    fn go_home(self) {
        self.run(crate::actions::Action::Space(crate::actions::SpaceId::Home));
    }
}

/// `n` and its noun, as one or many.
fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn too_big(format: Format, size: u64) -> String {
    keyflow_import::Refused::TooBig {
        format,
        size: usize::try_from(size).unwrap_or(usize::MAX),
        limit: format.limit(),
    }
    .to_string()
}

/// Whether a file drag is over Home: allowed to drop (else the browser opens the file).
pub fn over(event: &DragEvent) {
    event.prevent_default();
}

/// Files dropped on Home.
pub fn dropped(keyflow: Keyflow, event: &DragEvent) {
    event.prevent_default();
    keyflow.import_files(event.files());
}

/// Import, beside New chart: picks files. Where nothing can be kept (nobody is
/// signed in) it says why instead.
#[component]
pub fn ImportButton(
    /// Big enough for a thumb (a phone's Home).
    #[props(default)]
    touch: bool,
) -> Element {
    let keyflow: Keyflow = use_context();
    let blocked = keyflow.supply.read().as_ref().and_then(|supply| supply.import_blocked.clone());
    let pick = keyflow.supply.read().as_ref().and_then(|supply| supply.pick.clone());
    let round = keyflow.imports.read().round;
    let size = if touch {
        "display:inline-flex; align-items:center; box-sizing:border-box; height:44px; padding:0 16px; border-radius:22px; font-size:14px; font-weight:600;"
    } else {
        "display:inline-block; margin-right:8px; padding:4px 10px; border-radius:6px; font-size:12px;"
    };
    let look = format!("position:relative; {size} border:1px solid {RIM}; background:#1D1E22; color:{INK}; cursor:pointer;");
    let title = "Import .kf, ChordPro, MusicXML, iReal Pro, chord sheet (.txt) or MIDI files: or drop them on this page";
    match blocked {
        Some(why) => rsx! {
            button {
                "data-action": "chart.import",
                title,
                style: "{look} font-family:inherit;",
                onclick: move |_| {
                    let mut imports = keyflow.imports;
                    imports.set(Imports { said: Some(why.clone()), round, ..Imports::default() });
                },
                "Import"
            }
        },
        None if let Some(pick) = pick => rsx! {
            button { "data-action": "chart.import", title, style: "{look} font-family:inherit;", onclick: move |_| (pick.0)(), "Import" }
        },
        None => rsx! {
            label { "data-action": "chart.import", title, style: "{look}",
                "Import"
                input {
                    key: "{round}",
                    r#type: "file",
                    multiple: true,
                    accept: ACCEPT,
                    "aria-label": "Import charts from files",
                    "data-import-input": "",
                    style: "position:absolute; inset:0; width:100%; height:100%; opacity:0; cursor:pointer;",
                    onchange: move |event: FormEvent| keyflow.import_files(event.files()),
                }
            }
        },
    }
}

/// What the last Import did: how many came in and which didn't (and why), and
/// for each chart what its file had that the chart has no place for.
#[component]
pub fn ImportReport() -> Element {
    let keyflow: Keyflow = use_context();
    let imports = keyflow.imports.read().clone();
    let offer = keyflow
        .supply
        .read()
        .as_ref()
        .and_then(|supply| supply.banner.clone())
        .and_then(|banner| banner.offer);
    if imports.is_quiet() {
        return rsx! {};
    }
    let mut dismissed = keyflow.imports;
    let headline = imports.headline();
    let blocked = imports.said.is_some();
    rsx! {
        div {
            "data-import-report": if blocked { "blocked" } else if imports.waiting > 0 { "working" } else { "done" },
            role: "status",
            style: "display:flex; flex-direction:column; gap:10px; padding:12px 16px; border-radius:10px; border:1px solid {RIM}; background:#1D1E22; color:{INK};",
            div { style: "display:flex; align-items:center; gap:12px; flex-wrap:wrap;",
                span { style: "flex:1 1 220px; min-width:0; font-weight:700;",
                    if let Some(said) = &imports.said { "{said}" } else { "{headline}" }
                }
                if blocked && let Some(offer) = offer {
                    button {
                        "data-action": "import.offer",
                        style: "padding:6px 14px; border-radius:999px; border:0; background:{ACCENT}; color:{ON_ACCENT}; font:700 12px system-ui, sans-serif; cursor:pointer;",
                        onclick: move |_| (offer.press)(),
                        "{offer.label}"
                    }
                }
                if imports.waiting == 0 {
                    button {
                        "data-action": "import.dismiss",
                        style: "padding:4px 10px; border-radius:6px; border:1px solid {RIM}; background:transparent; color:{DIM}; font-size:12px; cursor:pointer;",
                        onclick: move |_| {
                            dismissed.set(Imports { round: imports.round, ..Imports::default() });
                            // The button goes, and would take the keyboard with it.
                            keyflow.page_takes_keys();
                        },
                        "Dismiss"
                    }
                }
            }
            if !imports.came.is_empty() && imports.waiting == 0 {
                crate::notes::SaveMark {}
            }
            for came in imports.came.iter().cloned() {
                div { key: "{came.from}", "data-import-came": "{came.title}", style: "display:flex; flex-direction:column; gap:3px; padding-top:8px; border-top:1px solid {RIM};",
                    div { style: "display:flex; gap:10px; align-items:baseline;",
                        span { style: "font-weight:600;", "{came.title}" }
                        span { style: "color:{FAINT}; font-size:11px; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;", "from {came.file}" }
                    }
                    if came.losses.is_empty() {
                        div { "data-import-lost": "none", style: "color:{DIM}; font-size:12px;", "All of it came over." }
                    } else {
                        div { style: "color:{DIM}; font-size:12px;", "Not brought over:" }
                        ul { "data-import-lost": "{came.losses.len()}", style: "margin:0; padding-left:18px; color:{INK}; font-size:12px;",
                            for (n, lost) in came.losses.iter().enumerate() {
                                li { key: "{n}", "{lost}" }
                            }
                        }
                    }
                    for (n, note) in came.notes.iter().enumerate() {
                        div { key: "{n}", "data-import-note": "", style: "color:{FAINT}; font-size:12px;", "{note}" }
                    }
                }
            }
            for (n, failed) in imports.failed.iter().cloned().enumerate() {
                div { key: "{n}", "data-import-failed": "{failed.file}", style: "display:flex; flex-direction:column; gap:2px; padding-top:8px; border-top:1px solid {RIM};",
                    span { style: "font-weight:600; color:#FD7273;", "{failed.file}" }
                    span { style: "color:{DIM}; font-size:12px;", "Didn't come in: {failed.why}. Nothing was changed." }
                }
            }
        }
    }
}
