//! A chart kept again under another name, and the chart out of the window: printed (a browser's print dialog saves it
//! as a PDF too; on a computer it is a PDF, opened to print), or saved as a `.kf`, a MusicXML or a MIDI file. What the window shows is what's
//! printed, a B♭ part when it is shown for one, and so is a MusicXML file; the
//! other files are the chart as written. The app says how each is done ([`HandOut`]): a window only
//! makes the pages.

use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use app_frame::look::{FAINT, INK, RIM};
use dioxus::prelude::*;
use keyflow_export::{Format, Transposed};
use notation_view::engraving::{Room, engrave};

use crate::actions::Action;
use crate::shown::{LeftOut, ShownFor};
use crate::state::Keyflow;

/// What takes the chart out of the window (the app's). Each starts at once
/// and answers how it went when it's over: a dialog can stay open for long.
/// `beside` is where the open chart is kept, a file's path (empty: nowhere).
pub trait HandOut {
    /// Print `pages`, each a whole A4 page as SVG, as `title`.
    fn print(&self, title: &str, pages: Vec<String>, beside: &str) -> Handing;
    /// Save `bytes` as a file called `name`, of the media type `kind`.
    fn save(&self, name: &str, kind: &str, bytes: &[u8], beside: &str) -> Handing;
}

/// The chart on its way out, and how it went.
pub type Handing = Pin<Box<dyn Future<Output = Handed>>>;

/// How handing the chart out went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Handed {
    /// Handed over (to the browser), which says the rest itself.
    Over,
    /// Done, and what to say of it: where the file is.
    Done(String),
    /// Not done, and why.
    Not(String),
}

impl Handed {
    /// What the window says of it, `lost` being what the file couldn't hold.
    fn said(self, lost: &[String]) -> Option<String> {
        let done = match self {
            Handed::Not(why) => return Some(why),
            Handed::Over if lost.is_empty() => return None,
            Handed::Over => "Saved".to_owned(),
            Handed::Done(words) => words,
        };
        Some(if lost.is_empty() {
            done
        } else {
            format!("{done}. Not in the file: {}", lost.join("; "))
        })
    }
}

/// A [`HandOut`] handed to the window: equal to itself only.
#[derive(Clone)]
pub struct HandsOut(pub Rc<dyn HandOut>);

impl PartialEq for HandsOut {
    fn eq(&self, other: &HandsOut) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The chart `text` as paper has it: its A4 pages, each an SVG of its own
/// with its letters and signs as outlines, so it needs no font.
///
/// # Errors
///
/// The text doesn't read as a chart.
pub fn paper(text: &str) -> Result<Vec<String>, String> {
    Ok(engrave(text, 0, Room::Page { zoom: 1.0 })?
        .pages
        .iter()
        .map(|page| page.svg())
        .collect())
}

/// `chart`'s pages on paper as `part` reads it, without what's `left` out.
fn pages_for(chart: &crate::chart::OpenChart, part: ShownFor, left: LeftOut) -> Result<Vec<String>, String> {
    let text = match part.part(chart) {
        Some(moved) => moved?.text,
        None => chart.text.clone(),
    };
    paper(&left.of(&text).unwrap_or(text))
}

/// `title` as the name of a file with `extension`: what a disk won't take in
/// one left out.
#[must_use]
pub fn file_name(title: &str, extension: &str) -> String {
    let kept: String = title
        .chars()
        .map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { ' ' } else { c })
        .collect();
    let words = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = words.trim_matches('.').trim();
    format!("{}.{extension}", if name.is_empty() { "Chart" } else { name })
}

impl Keyflow {
    /// The chart printed, or saved as a file; why it can't be, if so. How it
    /// went is said when it's over.
    pub(crate) fn hand_out(self, action: Action) -> Option<String> {
        let Some(HandsOut(out)) = self.supply.peek().as_ref().and_then(|supply| supply.hand_out.clone()) else {
            return Some("This window can't print or save a file".to_owned());
        };
        let chart = self.chart.peek();
        let (handing, lost) = match action {
            Action::SaveFile => {
                let name = file_name(&chart.title, "kf");
                (
                    out.save(&name, "text/plain;charset=utf-8", chart.text.as_bytes(), &chart.from),
                    Vec::new(),
                )
            }
            Action::SaveAs(format) => {
                let shown = *self.shown_for.peek();
                // A transposing instrument's part is written as it's read, and
                // sounds as the chart does; a capo's shapes are not.
                let part = match (format, shown) {
                    (Format::MusicXml, ShownFor::Bb | ShownFor::Eb | ShownFor::F) => shown.part(&chart),
                    _ => None,
                };
                let (title, file) = match part {
                    Some(part) => (
                        shown.titled(&chart.title),
                        part.and_then(|part| {
                            let written = Transposed {
                                steps: part.steps,
                                semitones: part.semitones.into(),
                            };
                            keyflow_export::part_as_musicxml(&part.text, written)
                        }),
                    ),
                    None => (chart.title.clone(), keyflow_export::export_text(&chart.text, format)),
                };
                match file {
                    Ok(file) => {
                        let name = file_name(&title, format.extension());
                        (out.save(&name, format.media_type(), &file.bytes, &chart.from), file.losses)
                    }
                    Err(why) => return Some(format!("Not saved: {why}")),
                }
            }
            _ => {
                let (shown, left) = (*self.shown_for.peek(), *self.left_out.peek());
                let (title, parts) = if action == Action::PrintParts {
                    (format!("{} · Parts", chart.title), ShownFor::INSTRUMENTS.to_vec())
                } else {
                    (shown.titled(&chart.title), vec![shown])
                };
                let pages: Result<Vec<Vec<String>>, String> = parts.into_iter().map(|part| pages_for(&chart, part, left)).collect();
                match pages {
                    Ok(pages) => (out.print(&title, pages.concat(), &chart.from), Vec::new()),
                    Err(why) => return Some(format!("Not printed: {why}")),
                }
            }
        };
        // Not the button's own task: the panel it's on may close first.
        dioxus::core::spawn_forever(async move {
            if let Some(words) = handing.await.said(&lost) {
                let mut said = self.said;
                said.set(Some(words));
            }
        });
        None
    }
}

/// Info's buttons for it: Make a copy, and in a window that can, those that
/// take the chart out of it.
#[component]
pub fn HandOutChoice() -> Element {
    let keyflow: Keyflow = use_context();
    let out = keyflow.supply.read().as_ref().is_some_and(|supply| supply.hand_out.is_some());
    let mut offers = vec![(Action::ChartSetup, "Chart setup"), (Action::CopyChart, "Make a copy")];
    if out {
        offers.extend([
            (Action::Print, "Print or save as PDF"),
            (Action::PrintParts, "Print every part"),
            (Action::SaveFile, "Save as .kf"),
        ]);
        offers.extend([
            (Action::SaveAs(Format::MusicXml), "Save as MusicXML"),
            (Action::SaveAs(Format::Midi), "Save as MIDI"),
        ]);
    }
    let heading = if out { "Copy, print and share" } else { "Copy" };
    let height = if keyflow.phone() { crate::arrangement::TOUCH } else { 28.0 };
    rsx! {
        div { style: "font-size:10px; font-weight:700; letter-spacing:0.1em; text-transform:uppercase; color:{FAINT}; margin:14px 0 8px;", "{heading}" }
        div { style: "display:flex; flex-wrap:wrap; gap:6px;",
            for (action, words) in offers {
                button {
                    key: "{words}",
                    "data-hand-out": "{action.id()}",
                    title: action.tip(&action.label()),
                    style: "height:{height}px; padding:0 12px; box-sizing:border-box; border-radius:8px; border:1px solid {RIM}; background:#1D1E22; color:{INK}; font-size:12px; font-weight:700; cursor:pointer;",
                    onclick: move |_| keyflow.run(action),
                    "{words}"
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Handed, file_name, pages_for, paper};
    use crate::chart::OpenChart;
    use crate::shown::{LeftOut, ShownFor};

    #[test]
    fn each_part_has_pages_of_its_own() {
        let chart = OpenChart::new("Song", "Song - Band\n#G 100bpm 4/4\n\nVS 2\n\"Easy\" G // C //\nEm\n");
        let pages: Vec<_> = ShownFor::INSTRUMENTS
            .map(|part| pages_for(&chart, part, LeftOut::default()).expect("pages"))
            .to_vec();
        assert!(pages.iter().all(|pages| pages.len() == 1));
        assert!(pages[1..].iter().all(|part| *part != pages[0]), "none is the chart as written");
        let bare = pages_for(&chart, ShownFor::Written, LeftOut { words: false, cues: true }).expect("pages");
        assert!(bare[0].len() < pages[0][0].len(), "the cue isn't printed");
    }

    #[test]
    fn a_chart_is_whole_pages_with_no_font_to_find() {
        let bars = "G D Em C\n".repeat(40);
        let pages = paper(&format!("Long Song\n#G 97bpm 4/4\n\nVS 160\n{bars}")).expect("it reads");
        assert!(pages.len() > 1, "{} pages", pages.len());
        for page in &pages {
            assert!(page.starts_with("<svg") && page.ends_with("</svg>"));
            assert!(!page.contains("<text"), "every letter is an outline");
        }
    }

    #[test]
    fn a_files_name_is_the_title_a_disk_takes() {
        assert_eq!(file_name("Harbor Lights", "kf"), "Harbor Lights.kf");
        assert_eq!(file_name("AC/DC: Who?", "musicxml"), "AC DC Who.musicxml");
        assert_eq!(file_name(" .. ", "mid"), "Chart.mid");
    }

    #[test]
    fn what_the_file_couldnt_hold_is_said_once_its_saved() {
        let lost = ["the lyrics".to_owned()];
        assert_eq!(Handed::Over.said(&[]), None);
        assert_eq!(Handed::Over.said(&lost).as_deref(), Some("Saved. Not in the file: the lyrics"));
        assert_eq!(
            Handed::Done("Saved as a.mid".to_owned()).said(&lost).as_deref(),
            Some("Saved as a.mid. Not in the file: the lyrics")
        );
        assert_eq!(
            Handed::Not("Not saved: no room".to_owned()).said(&lost).as_deref(),
            Some("Not saved: no room")
        );
    }
}
