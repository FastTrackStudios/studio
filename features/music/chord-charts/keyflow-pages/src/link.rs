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
