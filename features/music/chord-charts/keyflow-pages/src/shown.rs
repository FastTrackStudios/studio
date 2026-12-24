//! Who the chart is shown for: as it's written, for a transposing
//! instrument, with a capo, or with its chords in numbers. Only what this window draws changes: the
//! chart, what others see of it and what's played stay as written. While it
//! is shown for someone the page isn't edited (what is typed there would be
//! in the wrong key).

use app_frame::look::{DIM, FAINT, INK, RIM};
use chart::ChartPage;
use chart_editing::{Part, Spelled};
use dioxus::prelude::*;

use crate::actions::Action;
use crate::chart::OpenChart;
use crate::parts::{ACCENT, ON_ACCENT};
use crate::state::Keyflow;

/// Whose part the chart is drawn as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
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
    /// Someone who reads numbers: `1`, `6m`, `5/7`.
    Numbers,
    /// Someone who reads letters, of a chart in numbers.
    Letters,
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

    /// Every one, as the commands list them.
    #[must_use]
    pub fn all() -> impl Iterator<Item = ShownFor> {
        let spelled = [ShownFor::Numbers, ShownFor::Letters];
        ShownFor::INSTRUMENTS.into_iter().chain(ShownFor::CAPOS).chain(spelled)
    }

    /// The semitones from the written chart it can be read at, the shorter
    /// way first: an E♭ sax and a horn read a low tune above where it sounds.
    fn ways(self) -> Vec<i8> {
        match self {
            ShownFor::Written | ShownFor::Numbers | ShownFor::Letters => vec![0],
            ShownFor::Bb => vec![2],
            ShownFor::Eb => vec![-3, 9],
            ShownFor::F => vec![-5, 7],
            ShownFor::Capo(fret) => vec![-i8::try_from(fret).unwrap_or(0)],
        }
    }

    /// Its id, as commands and what's remembered name it.
    #[must_use]
    pub fn id(self) -> String {
        match self {
            ShownFor::Written => "written".to_owned(),
            ShownFor::Bb => "b-flat".to_owned(),
            ShownFor::Eb => "e-flat".to_owned(),
            ShownFor::F => "f".to_owned(),
            ShownFor::Capo(fret) => format!("capo-{fret}"),
            ShownFor::Numbers => "numbers".to_owned(),
            ShownFor::Letters => "letters".to_owned(),
        }
    }

    /// Who [`id`](Self::id) names.
    #[must_use]
    pub fn named(id: &str) -> Option<ShownFor> {
        ShownFor::all().find(|who| who.id() == id)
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
            ShownFor::Numbers => Some("Numbers".to_owned()),
            ShownFor::Letters => Some("Letters".to_owned()),
        }
    }

    /// `title`, with who it is shown for after it.
    #[must_use]
    pub fn titled(self, title: &str) -> String {
        self.name().map_or_else(|| title.to_owned(), |name| format!("{title} · {name}"))
    }

    /// `chart` as this part's own text, its name in the page's corner (none
    /// as written).
    ///
    /// # Errors
    ///
    /// Why it can't be moved, in words.
    pub fn part(self, chart: &OpenChart) -> Option<Result<Part, String>> {
        let name = self.name()?;
        let so = match self {
            ShownFor::Numbers => Some(Spelled::Numbers),
            ShownFor::Letters => Some(Spelled::Letters),
            _ => None,
        };
        if let Some(so) = so {
            let part = chart_editing::spelled(&chart.text, so).map(|text| Part {
                text,
                steps: 0,
                semitones: 0,
            });
            return Some(part.map_err(|why| why.to_string()));
        }
        let capo = matches!(self, ShownFor::Capo(_));
        let name = if capo { name } else { format!("{name} part") };
        Some(chart_editing::part_of(&chart.text, &self.ways(), &name, !capo).map_err(|why| why.to_string()))
    }

    /// `chart` as this part reads it: its text and its page, bar for bar
    /// the chart's own. None as written.
    ///
    /// # Errors
    ///
    /// Why it can't be moved, in words.
    pub fn of(self, chart: &OpenChart) -> Option<Result<(String, ChartPage), String>> {
        let part = self.part(chart)?;
        Some(part.and_then(|part| {
            let page = chart_editing::page_of(&part.text, &chart.tempo(), &chart.title)?;
            Ok((part.text, page))
        }))
    }
}

/// What a page leaves out of the chart: a singer needs no cues, a drummer no words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LeftOut {
    pub words: bool,
    pub cues: bool,
}

impl LeftOut {
    /// It as it's remembered.
    #[must_use]
    pub fn id(self) -> String {
        let named = [(self.words, "words"), (self.cues, "cues")];
        named
            .iter()
            .filter(|(out, _)| *out)
            .map(|(_, name)| *name)
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// What [`id`](Self::id) names.
    #[must_use]
    pub fn named(id: &str) -> LeftOut {
        let has = |name: &str| id.split(' ').any(|one| one == name);
        LeftOut {
            words: has("words"),
            cues: has("cues"),
        }
    }

    /// `text` without it; none when everything is shown.
    #[must_use]
    pub fn of(self, text: &str) -> Option<String> {
        (self != LeftOut::default()).then(|| chart_editing::leaving_out(text, self.words, self.cues))
    }
}

/// Who the chart is shown for, chosen in Info.
#[component]
pub fn ShownForChoice() -> Element {
    let keyflow: Keyflow = use_context();
    let shown = keyflow.shown_for;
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
            ShownFor::Numbers => "Each chord by its place in the key",
            ShownFor::Letters => "Each chord by its name",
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
                onclick: move |_| keyflow.show_for(if shown() == to { ShownFor::Written } else { to }),
                "{words}"
            }
        }
    };
    // The way its chords aren't written already.
    let other = if keyflow.last_page.read().in_numbers() {
        ShownFor::Letters
    } else {
        ShownFor::Numbers
    };
    let spelled = [ShownFor::Numbers, ShownFor::Letters]
        .into_iter()
        .filter(move |so| *so == other || *so == shown());
    let left = (keyflow.left_out)();
    let part = move |words: &'static str, lit: bool, action: Action| {
        let (ground, ink) = if lit { (ACCENT, ON_ACCENT) } else { ("#1D1E22", INK) };
        rsx! {
            button {
                "data-action": "{action.id()}",
                "data-lit": "{lit}",
                aria_pressed: "{lit}",
                title: action.tip(&action.label()),
                style: "min-width:{height}px; height:{height}px; padding:0 9px; box-sizing:border-box; border-radius:8px; border:1px solid {RIM}; background:{ground}; color:{ink}; font-size:12px; font-weight:700; cursor:pointer;",
                onclick: move |_| keyflow.run(action),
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
        div { style: row,
            span { style: "{label}", "Chords" }
            div { style: cells,
                for to in spelled {
                    {choice(to)}
                }
            }
        }
        div { style: row,
            span { style: "{label}", "On the page" }
            div { style: cells,
                {part("Lyrics", !left.words, Action::ShowLyrics)}
                {part("Cues", !left.cues, Action::ShowCues)}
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
    fn numbers_are_the_chords_places_in_the_chart_s_own_key() {
        let (key, chords) = first_chords(ShownFor::Numbers);
        assert_eq!(key.as_deref(), Some("G"));
        assert_eq!(chords, ["1", "4", "6m"]);
        assert_eq!(first_chords(ShownFor::Letters).1, ["G", "C", "Em"]);
    }

    #[test]
    fn a_choice_s_name_says_who_it_is() {
        assert!(ShownFor::all().all(|who| ShownFor::named(&who.id()) == Some(who)));
        assert_eq!(ShownFor::named("flute"), None);
    }

    #[test]
    fn a_part_says_whose_it_is_and_reads_treble() {
        let text = |who: ShownFor| who.part(&OpenChart::new("Song", CHART)).expect("moved").expect("it reads").text;
        assert!(text(ShownFor::Bb).contains("\\part \"B♭ part\"") && text(ShownFor::Bb).contains("treble"));
        assert!(text(ShownFor::Capo(2)).contains("\\part \"Capo 2\"") && !text(ShownFor::Capo(2)).contains("treble"));
    }

    #[test]
    fn what_is_left_out_is_remembered_and_never_the_chart() {
        for (words, cues) in [(false, false), (true, false), (false, true), (true, true)] {
            let left = LeftOut { words, cues };
            assert_eq!(LeftOut::named(&left.id()), left);
            assert_eq!(left.of(CHART).is_none(), !words && !cues);
        }
    }

    #[test]
    fn as_written_is_the_chart_itself_and_the_title_says_who_else_it_is_for() {
        assert!(ShownFor::Written.of(&OpenChart::new("Song", CHART)).is_none());
        assert_eq!(ShownFor::Written.titled("Song"), "Song");
        assert_eq!(ShownFor::Bb.titled("Song"), "Song · B♭");
        assert_eq!(ShownFor::Capo(2).titled("Song"), "Song · Capo 2");
    }
}
