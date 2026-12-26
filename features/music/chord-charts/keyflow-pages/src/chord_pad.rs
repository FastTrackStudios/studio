//! The chord in hand: what its keys change of it ([`crate::length_pad`] has
//! them), and the sections put in around it.

use chart::{ChartAction, ChartPage, ChartViewAction as V};
use dioxus::prelude::*;
use keyflow_lang::edit::chords;
use notation_view::gesture::Selected;
use notation_view::keys::{Held, PASTED, SELECT_ALL};

use crate::actions::{Action, SectionKind};
use crate::state::Keyflow;
use crate::theory;
use crate::touch_edit::{quality, rooted, signed};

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

/// Where a chart is gone on with: the first bar without a chord; one that
/// is full, its first.
#[must_use]
pub fn begins(page: &ChartPage) -> Option<(u32, u32)> {
    let bars = || page.sections.iter().flat_map(|section| &section.bars);
    let empty = |bar: &&chart::PageBar| !bar.slots.iter().any(|slot| matches!(slot.kind, chart::SlotKind::Chord { .. }));
    bars().find(empty).or_else(|| bars().next()).map(|bar| (bar.number, 1))
}

/// Where a chart half written is gone on with; none: chords go on after its
/// first empty bar, or it has none, so it is read and edited where it is.
#[must_use]
pub fn unfinished(page: &ChartPage) -> Option<(u32, u32)> {
    let chord = |bar: &&chart::PageBar| bar.slots.iter().any(|slot| matches!(slot.kind, chart::SlotKind::Chord { .. }));
    let bars = page.sections.iter().flat_map(|section| &section.bars);
    let last = bars.filter(chord).map(|bar| bar.number).last().unwrap_or(0);
    begins(page).filter(|(bar, _)| *bar > last)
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

/// The root of `symbol` alone.
pub(crate) fn root_of(symbol: &str) -> String {
    chords::parts(symbol).map_or_else(|| symbol.to_owned(), |(_, root, ..)| root.to_owned())
}

impl Keyflow {
    /// The bar and beat of the chord in hand; none: there is none, or it is
    /// off the beat.
    fn chord_in_hand(&self) -> Option<(u32, u32)> {
        let page = self.page.peek();
        page.hand.as_ref()?;
        let (bar, tick) = notation_view::modes::place(page.input.selected?);
        let beat = self.last_page.peek().bar(bar)?.beat_ticks();
        let tick = u32::try_from(tick).ok()?;
        tick.is_multiple_of(beat).then(|| (bar, tick / beat + 1))
    }

    /// The bar and beat the cursor is on.
    fn cursor_on(&self) -> (u32, u32) {
        let (bar, tick) = notation_view::modes::place(self.page.peek().input.cursor);
        let beat = self.last_page.peek().bar(bar).map_or(480, chart::PageBar::beat_ticks);
        (bar, u32::try_from(tick).unwrap_or(0) / beat + 1)
    }

    /// `does` with the bar the editing is in selected, as the marks and
    /// sections want it.
    fn beside_input(self, does: impl FnOnce(Self, u32)) {
        if self.page.peek().input.by_degree.is_none() {
            let bar = self.chord_at().map_or(1, |(bar, _)| bar);
            does(self, bar);
            return;
        }
        let bar = self.chord_in_hand().unwrap_or_else(|| self.cursor_on()).0;
        self.touch_does(V::LeaveChartInput);
        self.select(Selected::Bar(bar));
        does(self, bar);
    }

    /// `action` done to the bar the editing is in.
    pub(crate) fn mark_bar(self, action: Action) {
        let writes = self.page.peek().input.by_degree.is_some();
        let (bar, beat) = self.cursor_on();
        self.beside_input(|keyflow, _| keyflow.run(action));
        if writes {
            self.select(Selected::Beat { bar, beat });
            self.touch_lengths();
        }
    }

    /// A section of `kind` put in after the one the editing is in, which
    /// goes on in its first bar: the next key pressed writes there, by when
    /// the page has it.
    pub fn put_section(mut self, kind: SectionKind) {
        self.touch.write().choices = None;
        self.beside_input(|mut keyflow, bar| {
            let mut page = keyflow.last_page.peek().clone();
            let its = page
                .sections
                .iter()
                .find(|section| section.bars.iter().any(|each| each.number == bar));
            let end = its.and_then(|section| section.bars.last()).map_or(0, |bar| bar.number);
            let bars = as_long(&page, bar).unwrap_or_else(|| *keyflow.section_bars.peek());
            if let Err(why) = keyflow.add_section_of(kind, bars) {
                keyflow.said.set(Some(why));
                return;
            }
            page.clone_from(&keyflow.last_page.peek());
            page.sections
                .iter_mut()
                .for_each(|section| section.bars.retain(|each| each.number > end));
            if let Some((bar, beat)) = begins(&page) {
                keyflow.select(Selected::Beat { bar, beat });
            }
        });
    }

    /// The chord in hand an eighth early, or back on its beat.
    pub fn push_chord(mut self) {
        let Some((bar, beat)) = self.chord_in_hand() else {
            self.said.set(Some("A chord on a beat is pushed".to_owned()));
            return;
        };
        let pushed = pushed_at(&self.last_page.peek(), (bar, beat)).is_none();
        let _ = self.chart_done(vec![ChartAction::SetPush {
            bar,
            beat,
            pushed,
            by: chart::Push::default(),
        }]);
    }

    /// Whether the chord in hand comes early.
    pub(crate) fn hand_pushed(&self) -> bool {
        self.chord_in_hand()
            .is_some_and(|at| pushed_at(&self.last_page.read(), at).is_some())
    }

    /// The chord in hand made `chord`, where it is.
    pub(crate) fn set_hand(self, chord: Option<String>) {
        let Some(chord) = chord else { return };
        self.touch_does(V::TypeChord);
        let typed = format!("{PASTED}{chord}");
        for name in [SELECT_ALL, &typed, "Enter"] {
            let _ = self.keys().type_key(name, Held::default());
        }
    }

    fn hand(&self) -> Option<String> {
        self.page.peek().hand.clone()
    }

    /// The chord in hand with `pressed` put on its quality, or taken off.
    pub(crate) fn press_quality(self, pressed: &str) {
        let Some(symbol) = self.hand() else { return };
        let had = chords::parts(&symbol).map(|(_, _, had, _)| had.to_owned()).unwrap_or_default();
        self.set_hand(chords::with_quality(&symbol, &quality(&had, pressed)));
    }

    /// The key of the bass: the next degree is it; a bass there is taken off.
    pub(crate) fn press_bass(mut self) {
        let over = self
            .hand()
            .and_then(|symbol| symbol.split_once('/').map(|(over, _)| over.to_owned()));
        let choosing = self.touch.peek().bass;
        match over {
            Some(over) if !choosing => {
                self.touch.write().under = false;
                self.set_hand(Some(over));
            }
            _ => self.touch.with_mut(|touch| (touch.bass, touch.under) = (!choosing, false)),
        }
    }

    /// `degree` as the bass of the chord in hand, when one is being chosen.
    pub(crate) fn bass_on(mut self, degree: u8) -> bool {
        if !self.touch.peek().bass {
            return false;
        }
        let bar = self.chord_in_hand().map_or(1, |(bar, _)| bar);
        let name = in_key(&self.last_page.peek(), bar)[usize::from(degree.clamp(1, 7)) - 1].0.clone();
        self.set_hand(rooted(self.hand().as_deref(), &root_of(&name), true));
        // A sign now is the bass's.
        self.touch.with_mut(|touch| (touch.bass, touch.under) = (false, true));
        true
    }

    /// A sign for the bass just chosen; none was: not done.
    pub(crate) fn sign_bass(self, up: bool) -> bool {
        let under = self.touch.peek().under;
        if under {
            let sign = if up { '#' } else { 'b' };
            self.set_hand(self.hand().and_then(|symbol| signed(&symbol, sign, true)));
        }
        under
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
    fn a_chart_is_gone_on_with_at_its_first_bar_without_a_chord() {
        assert_eq!(begins(&page(SONG)), Some((4, 1)));
        assert_eq!(begins(&page("S\n120bpm 4/4 #D\n\nVS 2\nD | C\n")), Some((1, 1)));
    }

    #[test]
    fn a_chart_with_chords_after_an_empty_bar_stays_where_it_is_read() {
        assert_eq!(unfinished(&page(SONG)), Some((4, 1)));
        assert_eq!(unfinished(&page("S\n120bpm 4/4 #D\n\nVS 4\nr1 | r1 | r1 | r1\n")), Some((1, 1)));
        assert_eq!(unfinished(&page("S\n120bpm 4/4 #D\n\nVS 4\nD | r1 | G | A\n")), None);
        assert_eq!(unfinished(&page("S\n120bpm 4/4 #D\n\nVS 2\nD | C\n")), None);
    }

    #[test]
    fn the_key_s_chords_are_named_as_the_chart_writes_them() {
        let page = page(SONG);
        assert_eq!(in_key(&page, 1).map(|(name, _)| name), ["D", "Em", "F#m", "G", "A", "Bm", "C#dim"]);
    }

    #[test]
    fn the_next_section_is_as_long_as_this_one() {
        let page = page("S\n120bpm 4/4 #D\n\nVS 2\nD | C\n\nCH 3\nG | A | D\n");
        assert_eq!([as_long(&page, 1), as_long(&page, 4), as_long(&page, 9)], [Some(2), Some(3), None]);
    }

    #[test]
    fn a_bass_takes_the_sign_pressed_after_it() {
        let chosen = rooted(Some("D"), "F", true).expect("a bass");
        assert_eq!(signed(&chosen, '#', true).as_deref(), Some("D/F#"));
    }
}
