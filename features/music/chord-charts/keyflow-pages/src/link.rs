//! The chart and its text, selecting each other: what's selected on the
//! chart is its exact source range in the Text panel, and where the caret
//! is in the text is selected on the chart. Pure functions over the
//! text's places (`chart_document_text::places`) and the page.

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
            let ticks = page.bar(bar).map_or(96, |b| b.beat_ticks()) * beat.saturating_sub(1);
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
            let beat_ticks = page.bar(bar).map_or(96, |b| b.beat_ticks()).max(1);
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

/// The lines that changed between `old` and `new`: the byte range of
/// `old` they were, and the text they are now. Lines alike at either end
/// are kept as they are (an edit on the chart rewrites only the lines it
/// touches). None: the same text.
#[must_use]
pub fn changed_lines(old: &str, new: &str) -> Option<(std::ops::Range<usize>, String)> {
    if old == new {
        return None;
    }
    let (a, b): (Vec<&str>, Vec<&str>) = (old.split_inclusive('\n').collect(), new.split_inclusive('\n').collect());
    let front = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let back = a[front..]
        .iter()
        .rev()
        .zip(b[front..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let start: usize = a[..front].iter().map(|line| line.len()).sum();
    let end = old.len() - a[a.len() - back..].iter().map(|line| line.len()).sum::<usize>();
    let replacement = b[front..b.len() - back].concat();
    Some((start..end, replacement))
}
