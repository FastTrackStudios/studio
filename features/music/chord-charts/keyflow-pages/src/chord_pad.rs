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
use crate::parts::Glyph;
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

/// The place beside `at`, `by` 1 or -1: as far as the next chord goes, or
/// the chord on the way there. None past the chart's ends.
#[must_use]
pub fn along(page: &ChartPage, at: (u32, u32), pace: Pace, by: i32) -> Option<(u32, u32)> {
    let places = page.sections.iter().flat_map(|section| &section.bars).flat_map(|bar| {
        let step = pace.of(bar.beats()).max(1);
        (1..=bar.beats())
            .filter(move |beat| (beat - 1).is_multiple_of(step) || notation_view::touch::chord_on(bar, *beat).is_some())
            .map(|beat| (bar.number, beat))
    });
    if by < 0 {
        places.take_while(|place| *place < at).last()
    } else {
        places.skip_while(|place| *place <= at).next()
    }
}

/// The place a chord goes at or before `at`: a finger in the middle of a bar
/// means the bar while a chord takes a bar.
#[must_use]
pub fn settled(page: &ChartPage, (bar, beat): (u32, u32), pace: Pace) -> (u32, u32) {
    let next = page
        .bar(bar)
        .filter(|its| beat < its.beats())
        .map_or((bar + 1, 1), |_| (bar, beat + 1));
    along(page, next, pace, -1).filter(|at| at.0 == bar).unwrap_or((bar, beat))
}

/// How many bars a section after the one bar `bar` is in gets: as many, its
/// pickup not counted.
#[must_use]
pub fn as_long(page: &ChartPage, bar: u32) -> Option<u32> {
    let mut sections = page.sections.iter();
    let its = sections.find(|section| section.bars.iter().any(|each| each.number == bar))?;
    u32::try_from(its.bars.iter().filter(|bar| !bar.pickup).count())
        .ok()
        .filter(|bars| *bars > 0)
}

/// How early or late the chord on a bar and beat sounds, when it isn't on it.
#[must_use]
pub fn pushed_at(page: &ChartPage, (bar, beat): (u32, u32)) -> Option<chart::Push> {
    let its = page.bar(bar)?;
    let at = beat.checked_sub(1)? * its.beat_ticks();
    its.slots.iter().find(|slot| slot.at == at).and_then(|slot| match slot.kind {
        chart::SlotKind::Chord { pushed, .. } => pushed,
        _ => None,
    })
}

/// `chord` put on `at` in the place of the one there, which keeps its push
/// and its articulations (`text` is the chart's).
#[must_use]
pub fn reshaped(page: &ChartPage, text: &str, (bar, beat): (u32, u32), chord: String) -> Vec<ChartAction> {
    let push = pushed_at(page, (bar, beat)).map(|by| ChartAction::SetPush {
        bar,
        beat,
        pushed: true,
        by,
    });
    let marks = chart_editing::articulations_at(text, bar, beat)
        .into_iter()
        .map(|articulation| ChartAction::SetArticulation {
            bar,
            beat,
            articulation,
            on: true,
        });
    [ChartAction::SetChord { bar, beat, chord }]
        .into_iter()
        .chain(push)
        .chain(marks)
        .collect()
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
    let place = |(bar, beat): (u32, u32)| notation_view::gesture::on_beat(page, bar, beat);
    let on = |(bar, beat): (u32, u32)| notation_view::touch::chord_on(page.bar(bar)?, beat).map(|symbol| theory::shown(&symbol));
    match (wrote, caret) {
        (Some(wrote), _) => {
            let symbol = on(wrote.at).unwrap_or_else(|| "Rest".to_owned());
            if bass {
                return (
                    format!("{}/", symbol.split('/').next().unwrap_or_default()),
                    "Choose the bass".to_owned(),
                );
            }
            let next = if wrote.caret == wrote.at {
                "Next: a new bar".to_owned()
            } else {
                format!("Next: {}", place(wrote.caret))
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
        let bars = as_long(&self.last_page.peek(), bar).unwrap_or_else(|| *self.section_bars.peek());
        if let Err(why) = self.add_section_of(kind, bars) {
            self.said.set(Some(why));
            return;
        }
        self.touch.with_mut(|touch| {
            touch.choices = None;
            touch.wrote = None;
        });
        self.go_on_from(end);
    }

    /// `chord` written at the caret, which goes on; past the last bar, in a
    /// new one after it.
    pub fn put_chord(self, chord: String) {
        self.put(|bar, beat| ChartAction::SetChord { bar, beat, chord });
    }

    /// A rest written at the caret, which goes on.
    pub fn put_rest(self) {
        self.put(|bar, beat| ChartAction::SetRest { bar, beat });
    }

    /// The chord being shaped an eighth early, or back on its beat.
    pub fn push_chord(self) {
        let Some((bar, beat)) = self.shaped_at() else { return };
        let caret = self.chord_at();
        let pushed = pushed_at(&self.last_page.peek(), (bar, beat)).is_none();
        let set = ChartAction::SetPush {
            bar,
            beat,
            pushed,
            by: chart::Push::default(),
        };
        if self.chart_done(vec![set]).is_ok()
            && let Some((bar, beat)) = caret
        {
            self.select(Selected::Beat { bar, beat });
        }
    }

    /// What `set` makes for a bar and beat, done at the caret, which goes on.
    fn put(mut self, set: impl FnOnce(u32, u32) -> ChartAction) {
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
        let set = set(at.0, at.1);
        if self.chart_done(first.into_iter().chain([set]).collect()).is_err() {
            return;
        }
        let pace = self.touch.peek().pace;
        let caret = after(&self.last_page.peek(), at, pace).unwrap_or(at);
        self.touch.with_mut(|touch| {
            touch.wrote = Some(Wrote { at, caret });
            touch.bass = false;
            touch.under = false;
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
        let actions = reshaped(&self.last_page.peek(), &self.chart.peek().text, (bar, beat), chord);
        if self.chart_done(actions).is_ok()
            && let Some((bar, beat)) = caret
        {
            self.select(Selected::Beat { bar, beat });
        }
    }

    /// A chord's key pressed: the chord, or the bass being chosen.
    fn chord_pressed(mut self, symbol: &str) {
        if self.touch.peek().bass {
            self.reshape(rooted(self.shaped().as_deref(), &root_of(symbol), true));
            // A sign now is the bass's.
            self.touch.with_mut(|touch| (touch.bass, touch.under) = (false, true));
        } else {
            self.put_chord(symbol.to_owned());
        }
    }

    /// The caret on to the next place a chord goes, or back.
    pub fn step_chord(mut self, by: i32) {
        self.touch.with_mut(|touch| (touch.wrote, touch.bass) = (None, false));
        let page = self.last_page.peek().clone();
        let pace = self.touch.peek().pace;
        let to = match self.chord_at() {
            Some(at) => along(&page, at, pace, by).unwrap_or(at),
            None => match begins(&page) {
                Some(at) => at,
                None => return,
            },
        };
        self.select(Selected::Beat { bar: to.0, beat: to.1 });
    }

    /// Delete on the chord keys: the chord just written, else the one at the
    /// caret, which is then there; with none there, back to the one before.
    /// Never the bars selected.
    pub fn take_chord(mut self) {
        let Some((bar, beat)) = self.shaped_at() else { return };
        let there = self.shaped().is_some();
        let rested = !there && self.wrote().is_some();
        self.touch.write().wrote = None;
        if rested {
            // A rest just written: its place again, for a chord.
            self.select(Selected::Beat { bar, beat });
            return;
        }
        if there {
            self.select(Selected::Beat { bar, beat });
            self.touch_does(chart::ChartViewAction::ChartDelete);
            return;
        }
        let page = self.last_page.peek().clone();
        let before = std::iter::successors(along(&page, (bar, beat), Pace::Beat, -1), |at| along(&page, *at, Pace::Beat, -1));
        let on = |(bar, beat): &(u32, u32)| page.bar(*bar).and_then(|bar| notation_view::touch::chord_on(bar, *beat)).is_some();
        if let Some((bar, beat)) = before.into_iter().find(on) {
            self.select(Selected::Beat { bar, beat });
        }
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
        if touch.peek().bass || touch.peek().under {
            touch.with_mut(|touch| (touch.bass, touch.under) = (false, false));
        }
    }));
    // A finger in the middle of a bar chooses the place a chord goes.
    use_effect(use_reactive!(|at| {
        let Some(at) = at.filter(|_| keyflow.wrote().is_none()) else {
            return;
        };
        let to = settled(&keyflow.last_page.peek(), at, touch.peek().pace);
        if to != at {
            keyflow.select(Selected::Beat { bar: to.0, beat: to.1 });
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
            let mut touch = keyflow.touch;
            touch.write().under = false;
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
        let (symbol, shown) = (symbol.clone(), if now.bass || now.under { under.clone() } else { root.clone() });
        move |(sign, says): (char, &'static str)| {
            let symbol = symbol.clone();
            let lit = shown.contains(sign);
            rsx! {
                Key { key: "{sign}", mark: "sign-{says}", says, lit, off: !there, onpress: move |()| {
                    keyflow.reshape(symbol.as_deref().and_then(|symbol| {
                        let touch = keyflow.touch.peek();
                        signed(symbol, sign, touch.bass || touch.under)
                    }));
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
    let early = keyflow.shaped_at().and_then(|at| pushed_at(&page, at)).is_some();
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
            // A bass takes a sign as it's chosen; a root's are under More.
            if now.bass || now.under {
                for each in [('b', "♭"), ('#', "♯")] {
                    {sign_key(each)}
                }
            } else {
                Key { mark: "push", says: "Push", lit: early, off: !there, onpress: move |()| keyflow.push_chord() }
                Key { mark: "chord-rest", says: "Rest", glyph: Glyph::Rest, lit: false, onpress: move |()| keyflow.put_rest() }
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
        assert_eq!(told(&page, Some((2, 1)), wrote((1, 1), (2, 1)), false), say("D", "Next: 2.1.00"));
        assert_eq!(told(&page, Some((3, 3)), wrote((3, 1), (3, 3)), false), say("G", "Next: 3.3.00"));
        assert_eq!(told(&page, Some((2, 1)), wrote((2, 1), (2, 1)), false), say("C", "Next: a new bar"));
        assert_eq!(told(&page, Some((2, 1)), None, false), say("C", "2.1.00"));
        assert_eq!(told(&page, Some((2, 1)), None, true), say("C/", "Choose the bass"));
        assert_eq!(told(&page, Some((4, 1)), None, false), say("4.1.00", "Choose a chord"));
    }

    #[test]
    fn back_and_on_go_by_the_pace_and_stop_on_a_chord_off_it() {
        let page = page(SONG);
        assert_eq!(along(&page, (2, 1), Pace::Bar, 1), Some((3, 1)));
        assert_eq!(along(&page, (3, 1), Pace::Bar, 1), Some((3, 3)), "the A on beat 3");
        assert_eq!(along(&page, (4, 1), Pace::Bar, -1), Some((3, 3)));
        assert_eq!(along(&page, (2, 4), Pace::Bar, -1), Some((2, 1)));
        assert_eq!(along(&page, (2, 1), Pace::Half, -1), Some((1, 3)));
        assert_eq!(
            [along(&page, (1, 1), Pace::Bar, -1), along(&page, (4, 1), Pace::Bar, 1)],
            [None, None]
        );
    }

    #[test]
    fn a_finger_inside_a_bar_chooses_where_a_chord_goes() {
        let page = page(SONG);
        assert_eq!(settled(&page, (1, 3), Pace::Bar), (1, 1));
        assert_eq!(settled(&page, (3, 4), Pace::Bar), (3, 3), "the A it is over");
        assert_eq!(settled(&page, (1, 4), Pace::Half), (1, 3));
        assert_eq!(settled(&page, (4, 4), Pace::Beat), (4, 4));
        assert_eq!(settled(&page, (4, 4), Pace::Bar), (4, 1), "in the last bar too");
    }

    #[test]
    fn the_next_section_is_as_long_as_this_one() {
        let page = page("S\n120bpm 4/4 #D\n\nVS 2\nD | C\n\nCH 3\nG | A | D\n");
        assert_eq!([as_long(&page, 1), as_long(&page, 4), as_long(&page, 9)], [Some(2), Some(3), None]);
    }

    #[test]
    fn a_chord_shaped_keeps_its_push_and_its_accent() {
        let text = "S\n120bpm 4/4 #D\n\nVS 2\nD | '>C\n";
        let mut chart = crate::chart::OpenChart::new("S", text);
        let page = page(text);
        for action in reshaped(&page, text, (2, 1), "C7".to_owned()) {
            chart.apply(&action).expect("done");
        }
        assert!(["'>C7", ">'C7"].iter().any(|word| chart.text.contains(word)), "{}", chart.text);
    }

    #[test]
    fn a_bass_takes_the_sign_pressed_after_it() {
        let chosen = rooted(Some("D"), "F", true).expect("a bass");
        assert_eq!(signed(&chosen, '#', true).as_deref(), Some("D/F#"));
    }
}
