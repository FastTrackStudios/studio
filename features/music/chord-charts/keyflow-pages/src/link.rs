//! The chart and its text, selecting each other: what's selected on the
//! chart is its exact source range in the Text panel, and where the caret
//! is in the text is selected on the chart. Pure functions over the
//! text's places (`chart_document_text::places`) and the page.

use std::cell::RefCell;
use std::rc::Rc;

use chart::{ChartPage, SlotKind};
use chart_document_text::{Place, Placed};
use notation_view::gesture::Selected;

/// The chord slots of bar `bar` (page number), each with where it starts
/// and how long it is, in ticks.
fn chords_of(page: &ChartPage, bar: u32) -> Vec<(u32, u32)> {
    page.bar(bar)
        .map(|bar| {
            bar.slots
                .iter()
                .filter(|slot| matches!(slot.kind, SlotKind::Chord { .. }))
                .map(|slot| (slot.at, slot.length))
                .collect()
        })
        .unwrap_or_default()
}

/// The text `selected` is written as: a beat's chord (the one sounding on
/// it), a bar, bars, a section's header. None: it isn't written (a
/// recalled bar) or nothing is selected.
#[must_use]
pub fn range_of(places: &[Place], page: &ChartPage, selected: Selected) -> Option<(usize, usize)> {
    let find = |what: Placed| places.iter().find(|place| place.what == what).map(|place| (place.start, place.end));
    match selected {
        Selected::Nothing => None,
        Selected::Beat { bar, beat } => {
            let ticks = page.bar(bar).map_or(chart::TICKS_PER_WHOLE / 4, |b| b.beat_ticks()) * beat.saturating_sub(1);
            let chord = chords_of(page, bar).iter().rposition(|(at, _)| *at <= ticks);
            chord
                .and_then(|chord| find(Placed::Chord { bar, chord }))
                .or_else(|| find(Placed::Bar { bar }))
        }
        Selected::Bar(bar) => find(Placed::Bar { bar }),
        Selected::Bars { from, to } => {
            let (start, _) = find(Placed::Bar { bar: from })?;
            let (_, end) = find(Placed::Bar { bar: to })?;
            Some((start, end))
        }
        Selected::Section(section) => find(Placed::Section { section }),
    }
}

/// What the caret at byte `at` of the text is in, selected on the chart:
/// the chord (its beat), else the bar, else the section header.
#[must_use]
pub fn selected_at(places: &[Place], page: &ChartPage, at: usize) -> Selected {
    // The smallest thing holding it; a chord before the bar it fills.
    let rank = |what: Placed| match what {
        Placed::Chord { .. } => 0,
        Placed::Bar { .. } => 1,
        Placed::Section { .. } => 2,
    };
    let holding = places
        .iter()
        .filter(|place| place.start <= at && at <= place.end)
        .min_by_key(|place| (place.end - place.start, rank(place.what)));
    match holding.map(|place| place.what) {
        Some(Placed::Chord { bar, chord }) => {
            let beat_ticks = page.bar(bar).map_or(chart::TICKS_PER_WHOLE / 4, |b| b.beat_ticks()).max(1);
            match chords_of(page, bar).get(chord) {
                Some((start, _)) => Selected::Beat {
                    bar,
                    beat: start / beat_ticks + 1,
                },
                None => Selected::Bar(bar),
            }
        }
        Some(Placed::Bar { bar }) => Selected::Bar(bar),
        Some(Placed::Section { section }) => Selected::Section(section),
        None => Selected::Nothing,
    }
}

/// What byte `at` of the text belongs to, whatever is written there (words,
/// a cue, a line left empty): the last bar or section begun before it, else
/// the first there is.
#[must_use]
pub fn within(places: &[Place], at: usize) -> Option<Selected> {
    let begun = places.iter().filter(|place| place.start <= at).max_by_key(|place| place.start);
    let place = begun.or_else(|| places.iter().min_by_key(|place| place.start))?;
    Some(match place.what {
        Placed::Chord { bar, .. } | Placed::Bar { bar } => Selected::Bar(bar),
        Placed::Section { section } => Selected::Section(section),
    })
}

/// Where the bars and sections of one text are in another, someone else's
/// edit of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    /// Each bar written, in order, and where it is now; none: taken out.
    bars: Vec<(u32, Option<u32>)>,
    sections: Vec<(u32, Option<u32>)>,
}

impl Moved {
    /// None: one of them doesn't read, or nothing is at another number.
    #[must_use]
    pub fn between(had: &str, now: &str) -> Option<Moved> {
        // Each header and each bar a line of its own, as they come.
        let listed = |text: &str| {
            let mut all: Vec<(Placed, String)> = places(text)?
                .iter()
                .filter_map(|place| {
                    let words = text.get(place.start..place.end)?.replace('\n', " ");
                    match place.what {
                        Placed::Chord { .. } => None,
                        // How many bars it says it has is another at every bar added.
                        what @ Placed::Section { .. } => Some((what, format!("[{}]\n", words.replace(|c: char| c.is_ascii_digit(), "")))),
                        what @ Placed::Bar { .. } => Some((what, format!("{}\n", words.trim()))),
                    }
                })
                .collect();
            all.sort_by_key(|(what, _)| match *what {
                Placed::Bar { bar } | Placed::Chord { bar, .. } => (1, bar),
                Placed::Section { section } => (0, section),
            });
            Some(all)
        };
        let (had, now) = (listed(had)?, listed(now)?);
        let lines = |all: &[(Placed, String)]| all.iter().map(|(_, line)| line.as_str()).collect::<String>();
        let to = crate::live::lines_moved(&lines(&had), &lines(&now));
        let (mut bars, mut sections) = (Vec::new(), Vec::new());
        for ((what, _), to) in had.iter().zip(to) {
            let to = to.and_then(|to| now.get(to)).map(|(what, _)| *what);
            match (*what, to) {
                (Placed::Bar { bar }, Some(Placed::Bar { bar: to })) => bars.push((bar, Some(to))),
                (Placed::Bar { bar }, _) => bars.push((bar, None)),
                (Placed::Section { section }, Some(Placed::Section { section: to })) => sections.push((section, Some(to))),
                (Placed::Section { section }, _) => sections.push((section, None)),
                (Placed::Chord { .. }, _) => {}
            }
        }
        let still = bars.iter().chain(&sections).all(|(from, to)| *to == Some(*from));
        (!still).then_some(Moved { bars, sections })
    }

    /// Where bar `bar` is now. One with no text of its own (a recalled
    /// section's) goes with the last before it that has.
    #[must_use]
    pub fn bar(&self, bar: u32) -> Option<u32> {
        let at = self.bars.partition_point(|(from, _)| *from <= bar);
        let written = &self.bars[..at];
        match written.last() {
            Some((from, to)) if *from == bar => *to,
            _ => Some(written.iter().rev().find_map(|(from, to)| Some((*to)? + bar - from)).unwrap_or(bar)),
        }
    }

    /// Where section `section` is now.
    #[must_use]
    pub fn section(&self, section: u32) -> Option<u32> {
        let at = self.sections.iter().find(|(from, _)| *from == section);
        at.map_or(Some(section), |(_, to)| *to)
    }
}

/// `text`'s places, read once a text: the marks, the caret and the page's
/// hint all ask for the same one as a key is typed. None: it doesn't read.
#[must_use]
pub fn places(text: &str) -> Option<Rc<Vec<Place>>> {
    type Read = Option<Rc<Vec<Place>>>;
    thread_local! {
        // Two: the buffer's, and the chart's while it's behind.
        static LAST: RefCell<[(String, Read); 2]> = const { RefCell::new([(String::new(), None), (String::new(), None)]) };
    }
    LAST.with_borrow_mut(|last| {
        if text.is_empty() || last[0].0 != text {
            last.swap(0, 1);
        }
        if text.is_empty() || last[0].0 != text {
            last[0] = (text.to_owned(), chart_document_text::places(text).ok().map(Rc::new));
        }
        last[0].1.clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_of_the_text_is_in_its_section() {
        let text = "Song - Test\n#C 120bpm 4/4\n\nVS 4\nC F G C\n\nCH 4\nF G C F\n[lyrics]\n@1 Hold on\n\nVS 4\n\nBR 4\nAm F C G\n";
        let places = places(text).expect("it reads");
        let at = |words: &str| within(&places, text.find(words).expect("written") + 1);
        assert_eq!(at("Song"), Some(Selected::Section(1)), "before any: the first");
        assert_eq!(at("CH 4"), Some(Selected::Section(2)));
        assert_eq!(at("F G C F"), Some(Selected::Bar(5)));
        assert_eq!(at("Hold on"), Some(Selected::Bar(8)), "the chorus's words are in it");
        assert_eq!(at("\nBR"), Some(Selected::Section(4)));
        assert_eq!(within(&[], 3), None);
    }
}
