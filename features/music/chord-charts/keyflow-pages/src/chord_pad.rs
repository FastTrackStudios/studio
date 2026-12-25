//! The chord keys. The key's own seven chords come first, a press each;
//! then what shapes the chord just written (its quality, its bass, a sign);
//! then the chords this chart has used and the ones its key borrows. A
//! chord pressed is written where the caret is and the caret goes on to the
//! next place by itself, as typing does; the chord behind it stays the one
//! the shaping keys change ([`Wrote`]).

use chart::{ChartAction, ChartPage};
use dioxus::prelude::*;
use keyflow_lang::edit::chords;
use notation_view::gesture::Selected;

use crate::actions::{Action, SectionKind};
use crate::state::Keyflow;
use crate::theory;
use crate::touch_bar::{ChoiceRow, Key, Line};
use crate::touch_edit::{Choices, is_on, quality, rooted, signed};

/// Whole qualities, as written and as the key says them, that stand on the
/// first keys.
pub(crate) const QUALITIES: [(&str, &str); 6] = [
    ("m", "m"),
    ("7", "7"),
    ("maj7", "maj7"),
    ("m7", "m7"),
    ("sus4", "sus4"),
    ("add9", "add9"),
];
/// The rest of them, and what goes over a seventh.
pub(crate) const MORE: [(&str, &str); 12] = [
    ("6", "6"),
    ("9", "9"),
    ("11", "11"),
    ("13", "13"),
    ("sus2", "sus2"),
    ("dim", "dim"),
    ("aug", "aug"),
    ("m7b5", "ø"),
    ("b9", "♭9"),
    ("#9", "♯9"),
    ("#11", "♯11"),
    ("b13", "♭13"),
];

/// How far on the next chord goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pace {
    #[default]
    Bar,
    Half,
    Beat,
}

impl Pace {
    #[must_use]
    pub fn next(self) -> Pace {
        match self {
            Pace::Bar => Pace::Half,
            Pace::Half => Pace::Beat,
            Pace::Beat => Pace::Bar,
        }
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Pace::Bar => "Bar",
            Pace::Half => "Half",
            Pace::Beat => "Beat",
        }
    }

    /// The beats it is in a bar of `beats`: half of an odd bar is a beat.
    fn of(self, beats: u32) -> u32 {
        match self {
            Pace::Bar => beats,
            Pace::Half if beats.is_multiple_of(2) && beats > 2 => beats / 2,
            Pace::Half | Pace::Beat => 1,
        }
    }
}

/// The chord just written (`at`: its bar and beat) and where the caret went
/// (`caret`). It is the one being shaped until the caret is moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wrote {
    pub at: (u32, u32),
    pub caret: (u32, u32),
}

/// Where the chord after the one on `at` goes; none: past the last bar.
#[must_use]
pub fn after(page: &ChartPage, at: (u32, u32), pace: Pace) -> Option<(u32, u32)> {
    let mut bars = page
        .sections
        .iter()
        .flat_map(|section| &section.bars)
        .skip_while(|bar| bar.number != at.0);
    let bar = bars.next()?;
    let beat = at.1 + pace.of(bar.beats());
    if beat <= bar.beats() {
        return Some((bar.number, beat));
    }
    bars.next().map(|bar| (bar.number, 1))
}

/// Where a chart is gone on with: the first bar without a chord; one that
/// is full, its first.
#[must_use]
pub fn begins(page: &ChartPage) -> Option<(u32, u32)> {
    let bars = || page.sections.iter().flat_map(|section| &section.bars);
    let empty = |bar: &&chart::PageBar| !bar.slots.iter().any(|slot| matches!(slot.kind, chart::SlotKind::Chord { .. }));
    bars().find(empty).or_else(|| bars().next()).map(|bar| (bar.number, 1))
}

/// The key bar `at` is in: the last one written up to it.
fn key_at(page: &ChartPage, at: u32) -> Option<theory::Key> {
    page.sections
        .iter()
        .flat_map(|section| &section.bars)
        .take_while(|bar| bar.number <= at)
        .filter_map(|bar| bar.key.as_deref())
        .last()
        .or(page.key.as_deref())
        .and_then(theory::Key::read)
}

/// The seven chords of the key at bar `at`, as the chart writes them, each
/// with its numeral; a chart with no key has C's.
#[must_use]
pub fn in_key(page: &ChartPage, at: u32) -> [(String, &'static str); 7] {
    let key = key_at(page, at).or_else(|| theory::Key::read("C"));
    match key {
        Some(key) if page.in_numbers() => key.numbered(),
        Some(key) => key.chords(),
        None => std::array::from_fn(|_| (String::new(), "")),
    }
}

/// `count` chords worth a key beside the key's own: what this chart has
/// besides them, the nearest before bar `at` chosen, then what the key
/// borrows; each where the one before it leaves it, so that a chord written
/// moves no key from under the thumb unless it takes its place.
#[must_use]
pub fn beside(page: &ChartPage, at: u32, count: usize) -> Vec<String> {
    let own = in_key(page, at);
    let chords = page.sections.iter().flat_map(|section| &section.bars).flat_map(|bar| {
        bar.slots.iter().filter_map(move |slot| match &slot.kind {
            chart::SlotKind::Chord { symbol, .. } => Some((bar.number, symbol.clone())),
            _ => None,
        })
    });
    let (mut before, after): (Vec<_>, Vec<_>) = chords.partition(|(bar, _)| *bar <= at);
    before.reverse();
    let borrowed = key_at(page, at)
        .map(|key| key.borrowed(page.in_numbers()))
        .unwrap_or_default()
        .into_iter();
    let written: Vec<String> = before.iter().rev().chain(&after).map(|(_, symbol)| symbol.clone()).collect();
    let mut found: Vec<String> = Vec::new();
    for symbol in before.into_iter().chain(after).map(|(_, symbol)| symbol).chain(borrowed) {
        if found.len() < count && !found.contains(&symbol) && !own.iter().any(|(name, _)| *name == symbol) {
            found.push(symbol);
        }
    }
    // As the chart first has them; a borrowed one after.
    found.sort_by_key(|symbol| written.iter().position(|had| had == symbol).unwrap_or(usize::MAX));
    found
}

/// A chord of the key's as its key says it: a diminished one by its sign,
/// which fits.
fn on_its_key(symbol: &str) -> String {
    theory::shown(symbol).replace("dim", "°")
}

/// The root of `symbol` alone.
fn root_of(symbol: &str) -> String {
    chords::parts(symbol).map_or_else(|| symbol.to_owned(), |(_, root, ..)| root.to_owned())
}

/// What the line over the chord keys says: what is there, and what a chord
/// pressed does.
#[must_use]
pub fn told(page: &ChartPage, caret: Option<(u32, u32)>, wrote: Option<Wrote>, bass: bool) -> (String, String) {
    let place = |(bar, beat): (u32, u32)| {
        let named = page.called(bar);
        if beat == 1 { named } else { format!("{named}, beat {beat}") }
    };
    let on = |(bar, beat): (u32, u32)| notation_view::touch::chord_on(page.bar(bar)?, beat).map(|symbol| theory::shown(&symbol));
    match (wrote, caret) {
        (Some(wrote), _) => {
            let symbol = on(wrote.at).unwrap_or_default();
            if bass {
                return (
                    format!("{}/", symbol.split('/').next().unwrap_or_default()),
                    "Choose the bass".to_owned(),
                );
            }
            let next = if wrote.caret == wrote.at {
                "Next: a new bar".to_owned()
            } else {
                format!("Next: {}", place(wrote.caret).to_lowercase())
            };
            (symbol, next)
        }
        (None, Some(at)) => match on(at) {
            Some(symbol) if bass => (
                format!("{}/", symbol.split('/').next().unwrap_or_default()),
                "Choose the bass".to_owned(),
            ),
            Some(symbol) => (symbol, place(at)),
            None => (place(at), "Choose a chord".to_owned()),
        },
        (None, None) => begins(page).map_or_else(
            || ("No bars yet".to_owned(), "Add a section".to_owned()),
            |at| (place(at), "Choose a chord".to_owned()),
        ),
    }
}

impl Keyflow {
    /// The chord just written, while the caret is where it left it.
    #[must_use]
    pub fn wrote(&self) -> Option<Wrote> {
        let caret = self.chord_at()?;
        (self.touch)().wrote.filter(|wrote| wrote.caret == caret)
    }

    /// The place the shaping keys change: the chord just written, else the
    /// caret's.
    fn shaped_at(&self) -> Option<(u32, u32)> {
        self.wrote().map(|wrote| wrote.at).or_else(|| self.chord_at())
    }

    /// The chord they change; none: nothing there yet.
    fn shaped(&self) -> Option<String> {
        let (bar, beat) = self.shaped_at()?;
        notation_view::touch::chord_on(self.last_page.read().bar(bar)?, beat)
    }

    /// The caret on the first bar after `bar` without a chord, unless
    /// there's none.
    fn go_on_from(self, bar: u32) {
        let mut page = self.last_page.peek().clone();
        page.sections
            .iter_mut()
            .for_each(|section| section.bars.retain(|each| each.number > bar));
        if let Some((bar, beat)) = begins(&page) {
            self.select(Selected::Beat { bar, beat });
        }
    }

    /// A section of `kind` put in after the one the caret is in, the caret
    /// on its first bar.
    pub fn put_section(mut self, kind: SectionKind) {
        let bar = self.shaped_at().map_or(0, |(bar, _)| bar);
        let last = |page: &ChartPage| {
            let mut sections = page.sections.iter();
            let its = sections.find(|section| section.bars.iter().any(|each| each.number == bar));
            its.and_then(|section| section.bars.last()).map_or(0, |bar| bar.number)
        };
        let end = last(&self.last_page.peek());
        self.run(Action::AddSection(kind));
        self.touch.with_mut(|touch| {
            touch.choices = None;
            touch.wrote = None;
        });
        self.go_on_from(end);
    }

    /// `chord` written at the caret, which goes on; past the last bar, in a
    /// new one after it.
    pub fn put_chord(mut self, chord: String) {
        let page = self.last_page.peek().clone();
        let Some(caret) = self.chord_at().or_else(|| begins(&page)) else {
            return;
        };
        let ended = self.wrote().is_some_and(|wrote| wrote.at == wrote.caret);
        let (at, first) = if ended {
            ((caret.0 + 1, 1), Some(ChartAction::AddBar { after: caret.0 }))
        } else {
            (caret, None)
        };
        let set = ChartAction::SetChord {
            bar: at.0,
            beat: at.1,
            chord,
        };
        if self.chart_done(first.into_iter().chain([set]).collect()).is_err() {
            return;
        }
        let pace = self.touch.peek().pace;
        let caret = after(&self.last_page.peek(), at, pace).unwrap_or(at);
        self.touch.with_mut(|touch| {
            touch.wrote = Some(Wrote { at, caret });
            touch.bass = false;
        });
        self.select(Selected::Beat {
            bar: caret.0,
            beat: caret.1,
        });
    }

    /// The chord being shaped made `chord`, the caret where it was.
    fn reshape(self, chord: Option<String>) {
        let (Some((bar, beat)), Some(chord)) = (self.shaped_at(), chord) else {
            return;
        };
        let caret = self.chord_at();
        if self.chart_done(vec![ChartAction::SetChord { bar, beat, chord }]).is_ok()
            && let Some((bar, beat)) = caret
        {
            self.select(Selected::Beat { bar, beat });
        }
    }

    /// A chord's key pressed: the chord, or the bass being chosen.
    fn chord_pressed(mut self, symbol: &str) {
        if self.touch.peek().bass {
            self.reshape(rooted(self.shaped().as_deref(), &root_of(symbol), true));
            self.touch.write().bass = false;
        } else {
            self.put_chord(symbol.to_owned());
        }
    }

    /// Delete on the chord keys: the chord just written, the caret back on
    /// its place; else the one at the caret.
    pub fn take_chord(mut self) {
        if let Some(wrote) = self.wrote() {
            self.select(Selected::Beat {
                bar: wrote.at.0,
                beat: wrote.at.1,
            });
            self.touch.write().wrote = None;
        }
        self.touch_does(chart::ChartViewAction::ChartDelete);
    }
}

#[component]
pub fn ChordPad() -> Element {
    let keyflow: Keyflow = use_context();
    let mut touch = keyflow.touch;
    let page = keyflow.last_page.read().clone();
    let now = touch();
    // Another beat: its root first again.
    let at = keyflow.chord_at();
    use_effect(use_reactive!(|at| {
        let _ = at;
        if touch.peek().bass {
            touch.write().bass = false;
        }
    }));
    // Always somewhere: with nothing chosen, where the chart is gone on with.
    use_effect(move || {
        if keyflow.page.read().selected == Selected::Nothing {
            keyflow.go_on_from(0);
        }
    });
    let symbol = keyflow.shaped();
    let there = symbol.is_some();
    let (root, had, under) = symbol
        .as_deref()
        .and_then(chords::parts)
        .map(|(_, root, quality, under)| (root.to_owned(), quality.to_owned(), under.trim_start_matches('/').to_owned()))
        .unwrap_or_default();
    let bar = keyflow.shaped_at().map_or(1, |(bar, _)| bar);
    let shape = {
        let symbol = symbol.clone();
        move |written: &str, had: &str| {
            let now = quality(had, written);
            keyflow.reshape(symbol.as_deref().and_then(|symbol| chords::with_quality(symbol, &now)));
        }
    };
    let quality_key = move |(written, says): (&'static str, &'static str)| {
        let (shape, had) = (shape.clone(), had.clone());
        let lit = there && is_on(&had, written);
        rsx! {
            Key { key: "{written}", mark: "quality-{written}", says, lit, off: !there, onpress: move |()| shape(written, &had) }
        }
    };
    let sign_key = {
        let (symbol, shown) = (symbol.clone(), if now.bass { under.clone() } else { root.clone() });
        move |(sign, says): (char, &'static str)| {
            let symbol = symbol.clone();
            let lit = shown.contains(sign);
            rsx! {
                Key { key: "{sign}", mark: "sign-{says}", says, lit, off: !there, onpress: move |()| {
                    keyflow.reshape(symbol.as_deref().and_then(|symbol| signed(symbol, sign, keyflow.touch.peek().bass)));
                } }
            }
        }
    };
    if now.rest {
        let roots = if page.in_numbers() {
            ["1", "2", "3", "4", "5", "6", "7"]
        } else {
            ["C", "D", "E", "F", "G", "A", "B"]
        };
        let (first, second) = MORE.split_at(7);
        return rsx! {
            Line {
                for name in roots {
                    Key { key: "{name}", mark: "root-{name}", says: name, lit: there && root.trim_matches(['#', 'b']) == name, strong: true, onpress: move |()| keyflow.chord_pressed(name) }
                }
            }
            Line {
                for each in first.iter().copied() {
                    {quality_key(each)}
                }
            }
            Line {
                for each in second.iter().copied() {
                    {quality_key(each)}
                }
                for each in [('b', "♭"), ('#', "♯")] {
                    {sign_key(each)}
                }
            }
        };
    }
    let own = in_key(&page, bar);
    let whole = symbol.clone().unwrap_or_default();
    rsx! {
        Line {
            for (n, (name, numeral)) in own.into_iter().enumerate() {
                {
                    let says = on_its_key(&if now.bass { root_of(&name) } else { name.clone() });
                    let lit = there && if now.bass { root_of(&name) == under } else { name == whole };
                    rsx! {
                        Key { key: "{n}", mark: "degree-{n + 1}", says, under: if now.bass { "" } else { numeral }, lit, strong: true, tint: u8::try_from(n + 1).ok().and_then(crate::degree_tints::of), onpress: move |()| keyflow.chord_pressed(&name) }
                    }
                }
            }
        }
        Line {
            for each in QUALITIES {
                {quality_key(each)}
            }
            Key { mark: "bass", says: if under.is_empty() { "/".to_owned() } else { format!("/{}", theory::shown(&under)) }, lit: now.bass || !under.is_empty(), off: !there, onpress: move |()| {
                let bare = symbol.as_deref().and_then(|symbol| symbol.split_once('/')).map(|(over, _)| over.to_owned());
                match bare {
                    // One there, and not being chosen: taken off.
                    Some(over) if !now.bass => keyflow.reshape(Some(over)),
                    _ => touch.write().bass = !now.bass,
                }
            } }
        }
        if let Some(choices) = now.choices {
            ChoiceRow { choices }
        } else {
        Line {
            for each in [('b', "♭"), ('#', "♯")] {
                {sign_key(each)}
            }
            for name in beside(&page, bar, 3) {
                {
                    let says = theory::shown(&name);
                    let lit = there && name == whole;
                    rsx! {
                        Key { key: "{name}", mark: "beside-{name}", says, lit, onpress: move |()| keyflow.chord_pressed(&name) }
                    }
                }
            }
            Key { mark: "open-Section", says: "Sect.", under: "add", lit: false, onpress: move |()| touch.write().choices = Some(Choices::Section) }
            Key { mark: "pace", says: now.pace.name(), under: "each", lit: false, onpress: move |()| touch.with_mut(|touch| touch.pace = touch.pace.next()) }
        }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(text: &str) -> ChartPage {
        crate::chart::OpenChart::new("S", text).page().expect("reads")
    }

    const SONG: &str = "S\n120bpm 4/4 #D\n\nVS 4\nD | C | G A | r1\n";

    #[test]
    fn the_caret_goes_on_by_the_pace_and_stops_at_the_last_bar() {
        let page = page(SONG);
        assert_eq!(after(&page, (1, 1), Pace::Bar), Some((2, 1)));
        assert_eq!(after(&page, (1, 1), Pace::Half), Some((1, 3)));
        assert_eq!(after(&page, (1, 3), Pace::Half), Some((2, 1)));
        assert_eq!(after(&page, (1, 4), Pace::Beat), Some((2, 1)));
        assert_eq!(
            after(&page, (3, 3), Pace::Bar),
            Some((4, 1)),
            "from the middle of a bar, the next one"
        );
        assert_eq!(after(&page, (4, 1), Pace::Bar), None);
    }

    #[test]
    fn a_chart_is_gone_on_with_at_its_first_bar_without_a_chord() {
        assert_eq!(begins(&page(SONG)), Some((4, 1)));
        assert_eq!(begins(&page("S\n120bpm 4/4 #D\n\nVS 2\nD | C\n")), Some((1, 1)));
    }

    #[test]
    fn the_key_s_chords_come_first_then_the_chart_s_then_the_borrowed() {
        let page = page(SONG);
        assert_eq!(in_key(&page, 1).map(|(name, _)| name), ["D", "Em", "F#m", "G", "A", "Bm", "C#dim"]);
        let found = beside(&page, 4, 4);
        assert_eq!(
            found.first().map(String::as_str),
            Some("C"),
            "used here, and not in the key: {found:?}"
        );
        assert_eq!(found.len(), 4, "filled with what D borrows: {found:?}");
        assert!(!found.contains(&"G".to_owned()));
        let two = self::page("S\n120bpm 4/4 #D\n\nVS 4\nC | E7 | C | r1\n");
        assert_eq!(beside(&two, 3, 2), beside(&two, 2, 2), "used again, a chord keeps its key's place");
    }

    #[test]
    fn the_line_says_the_chord_just_written_and_where_the_next_goes() {
        let page = page(SONG);
        let wrote = |at, caret| Some(Wrote { at, caret });
        let say = |main: &str, sub: &str| (main.to_owned(), sub.to_owned());
        assert_eq!(told(&page, Some((2, 1)), wrote((1, 1), (2, 1)), false), say("D", "Next: bar 2"));
        assert_eq!(
            told(&page, Some((3, 3)), wrote((3, 1), (3, 3)), false),
            say("G", "Next: bar 3, beat 3")
        );
        assert_eq!(told(&page, Some((2, 1)), wrote((2, 1), (2, 1)), false), say("C", "Next: a new bar"));
        assert_eq!(told(&page, Some((2, 1)), None, false), say("C", "Bar 2"));
        assert_eq!(told(&page, Some((2, 1)), None, true), say("C/", "Choose the bass"));
        assert_eq!(told(&page, Some((4, 1)), None, false), say("Bar 4", "Choose a chord"));
    }
}
