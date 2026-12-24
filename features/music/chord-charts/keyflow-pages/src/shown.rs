//! Who the chart is shown for: as it's written, for a transposing
//! instrument, or with a capo. Only what this window draws changes: the
//! chart, what others see of it and what's played stay as written. While it
//! is shown for someone the page isn't edited (what is typed there would be
//! in the wrong key).

use app_frame::look::{DIM, FAINT, INK, RIM};
use chart::ChartPage;
use dioxus::prelude::*;

use crate::chart::OpenChart;
use crate::parts::{ACCENT, ON_ACCENT};
use crate::state::Keyflow;

/// Whose part the chart is drawn as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShownFor {
    /// At the pitch it's written.
    #[default]
    Written,
    /// Trumpet, clarinet, tenor sax: a C sounds B♭.
    Bb,
    /// Alto and baritone sax: a C sounds E♭.
    Eb,
    /// French horn: a C sounds F.
    F,
    /// A guitar with its capo on this fret: the shapes it plays.
    Capo(u8),
}

impl ShownFor {
    pub const INSTRUMENTS: [ShownFor; 4] = [ShownFor::Written, ShownFor::Bb, ShownFor::Eb, ShownFor::F];
    pub const CAPOS: [ShownFor; 7] = [
        ShownFor::Capo(1),
        ShownFor::Capo(2),
        ShownFor::Capo(3),
        ShownFor::Capo(4),
        ShownFor::Capo(5),
        ShownFor::Capo(6),
        ShownFor::Capo(7),
    ];

    /// How many semitones from the written chart, the shorter way round.
    #[must_use]
    pub fn semitones(self) -> i8 {
        match self {
            ShownFor::Written => 0,
            ShownFor::Bb => 2,
            ShownFor::Eb => -3,
            ShownFor::F => -5,
            ShownFor::Capo(fret) => -i8::try_from(fret).unwrap_or(0),
        }
    }

    /// Its name as the title says it (`B♭`, `Capo 2`); none as written.
    #[must_use]
    pub fn name(self) -> Option<String> {
        match self {
            ShownFor::Written => None,
            ShownFor::Bb => Some("B♭".to_owned()),
            ShownFor::Eb => Some("E♭".to_owned()),
            ShownFor::F => Some("F".to_owned()),
            ShownFor::Capo(fret) => Some(format!("Capo {fret}")),
        }
    }

    /// `title`, with who it is shown for after it.
    #[must_use]
    pub fn titled(self, title: &str) -> String {
        self.name().map_or_else(|| title.to_owned(), |name| format!("{title} · {name}"))
    }

    /// `chart` as this part reads it: its text and its page, bar for bar
    /// the chart's own. None as written.
    ///
    /// # Errors
    ///
    /// Why it can't be moved, in words.
    pub fn of(self, chart: &OpenChart) -> Option<Result<(String, ChartPage), String>> {
        (self != ShownFor::Written).then(|| {
            let text = chart_editing::transpose(&chart.text, self.semitones()).map_err(|why| why.to_string())?;
            let page = chart_editing::page_of(&text, &chart.tempo(), &chart.title)?;
            Ok((text, page))
        })
    }
}

/// Who the chart is shown for, chosen in Info.
#[component]
pub fn ShownForChoice() -> Element {
    let keyflow: Keyflow = use_context();
    let mut shown = keyflow.shown_for;
    let height = if keyflow.phone() { crate::arrangement::TOUCH } else { 26.0 };
    let choice = move |to: ShownFor| {
        let lit = shown() == to;
        let (ground, ink) = if lit { (ACCENT, ON_ACCENT) } else { ("#1D1E22", INK) };
        let words = match to {
            ShownFor::Written => "As written".to_owned(),
            ShownFor::Capo(fret) => fret.to_string(),
            instrument => instrument.name().unwrap_or_default(),
        };
        let title = match to {
            ShownFor::Written => "At the pitch it's written",
            ShownFor::Bb => "For trumpet, clarinet or tenor sax",
            ShownFor::Eb => "For alto or baritone sax",
            ShownFor::F => "For French horn",
            ShownFor::Capo(_) => "The shapes to play with the capo on this fret",
        };
        rsx! {
            button {
                key: "{to:?}",
                "data-shown-for": "{to:?}",
                "data-lit": "{lit}",
                aria_pressed: "{lit}",
                title,
                style: "min-width:{height}px; height:{height}px; padding:0 9px; box-sizing:border-box; border-radius:8px; border:1px solid {RIM}; background:{ground}; color:{ink}; font-size:12px; font-weight:700; cursor:pointer;",
                // Pressed again, it's as written.
                onclick: move |_| shown.set(if shown() == to { ShownFor::Written } else { to }),
                "{words}"
            }
        }
    };
    let row = "display:flex; align-items:center; gap:10px; padding:3px 0; font-size:13px;";
    let cells = "flex:1 1 0; min-width:0; display:flex; flex-wrap:wrap; gap:4px;";
    let label = format!("flex:none; width:70px; color:{DIM};");
    rsx! {
        div { style: "font-size:10px; font-weight:700; letter-spacing:0.1em; text-transform:uppercase; color:{FAINT}; margin:14px 0 8px;", "Shown for" }
        div { style: row,
            span { style: "{label}", "Instrument" }
            div { style: cells,
                for to in ShownFor::INSTRUMENTS {
                    {choice(to)}
                }
            }
        }
        div { style: row,
            span { style: "{label}", "Capo" }
            div { style: cells,
                for to in ShownFor::CAPOS {
                    {choice(to)}
                }
            }
        }
        if shown() != ShownFor::Written {
            div { style: "font-size:12px; line-height:1.4; color:{DIM}; padding:4px 0;",
                "Only here: the chart stays as written, for everyone else and for playback. Choose As written to edit on the page."
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHART: &str = "Song - Band\n#G 100bpm 4/4\n\nVS 2\nG // C //\nEm\n";

    fn first_chords(to: ShownFor) -> (Option<String>, Vec<String>) {
        let (_, page) = to.of(&OpenChart::new("Song", CHART)).expect("moved").expect("it reads");
        let chords = page
            .bars()
            .flat_map(|bar| &bar.slots)
            .filter_map(|slot| match &slot.kind {
                chart::SlotKind::Chord { symbol, .. } => Some(symbol.clone()),
                _ => None,
            })
            .collect();
        (page.key.clone(), chords)
    }

    #[test]
    fn each_part_reads_the_chart_in_its_own_key() {
        let read = |key: &str, chords: [&str; 3]| (Some(key.to_owned()), chords.map(str::to_owned).to_vec());
        assert_eq!(first_chords(ShownFor::Bb), read("A", ["A", "D", "F#m"]));
        assert_eq!(first_chords(ShownFor::Eb), read("E", ["E", "A", "C#m"]));
        assert_eq!(first_chords(ShownFor::F), read("D", ["D", "G", "Bm"]));
        assert_eq!(first_chords(ShownFor::Capo(5)), read("D", ["D", "G", "Bm"]));
    }

    #[test]
    fn as_written_is_the_chart_itself_and_the_title_says_who_else_it_is_for() {
        assert!(ShownFor::Written.of(&OpenChart::new("Song", CHART)).is_none());
        assert_eq!(ShownFor::Written.titled("Song"), "Song");
        assert_eq!(ShownFor::Bb.titled("Song"), "Song · B♭");
        assert_eq!(ShownFor::Capo(2).titled("Song"), "Song · Capo 2");
    }
}
