//! A chart kept again under another name, and the chart out of the window: printed (a browser's print dialog saves it
//! as a PDF too), or saved as a `.kf`, a MusicXML or a MIDI file. What the window shows is what's
//! printed, a B♭ part when it is shown for one, and so is a MusicXML file; the
//! other files are the chart as written. The app says how each is done ([`HandOut`]): a window only
//! makes the pages.

use std::rc::Rc;

use app_frame::look::{FAINT, INK, RIM};
use dioxus::prelude::*;
use keyflow_export::{Format, Transposed};
use notation_view::engraving::{Room, engrave};

use crate::actions::Action;
use crate::shown::ShownFor;
use crate::state::Keyflow;

/// What takes the chart out of the window (the app's).
pub trait HandOut {
    /// Print `pages`, each a whole A4 page as SVG, as `title`.
    fn print(&self, title: &str, pages: Vec<String>);
    /// Save `bytes` as a file called `name`, of the media type `kind`.
    fn save(&self, name: &str, kind: &str, bytes: &[u8]);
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
    /// The chart printed, or saved as a file; why not, if so.
    pub(crate) fn hand_out(self, action: Action) -> Option<String> {
        let Some(HandsOut(out)) = self.supply.peek().as_ref().and_then(|supply| supply.hand_out.clone()) else {
            return Some("Printing and saving a file are in Keyflow on the web for now".to_owned());
        };
        let chart = self.chart.peek();
        if action == Action::SaveFile {
            out.save(&file_name(&chart.title, "kf"), "text/plain;charset=utf-8", chart.text.as_bytes());
            return None;
        }
        if let Action::SaveAs(format) = action {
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
            return match file {
                Ok(file) => {
                    out.save(&file_name(&title, format.extension()), format.media_type(), &file.bytes);
                    (!file.losses.is_empty()).then(|| format!("Saved. Not in the file: {}", file.losses.join("; ")))
                }
                Err(why) => Some(format!("Not saved: {why}")),
            };
        }
        let shown = *self.shown_for.peek();
        let pages = match shown.of(&chart) {
            Some(read) => read.and_then(|(text, _)| paper(&text)),
            None => paper(&chart.text),
        };
        match pages {
            Ok(pages) => {
                out.print(&shown.titled(&chart.title), pages);
                None
            }
            Err(why) => Some(format!("Not printed: {why}")),
        }
    }
}

/// Info's buttons for it: Make a copy, and in a window that can, those that
/// take the chart out of it.
#[component]
pub fn HandOutChoice() -> Element {
    let keyflow: Keyflow = use_context();
    let out = keyflow.supply.read().as_ref().is_some_and(|supply| supply.hand_out.is_some());
    let mut offers = vec![(Action::CopyChart, "Make a copy")];
    if out {
        offers.extend([(Action::Print, "Print or save as PDF"), (Action::SaveFile, "Save as .kf")]);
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
    use super::{file_name, paper};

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
}
