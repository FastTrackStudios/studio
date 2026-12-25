//! A chart two people write at once. In the song it is several things made of
//! one text (its item's MIDI, the item it is drawn on, the typed chart, the
//! section regions), numbered by place, so two people's changes to those can't
//! be put side by side. The text can, word by word; the rest is laid from it
//! again.

use std::collections::BTreeSet;

use item::{Item, ItemAction, KindValue};
use marker::MarkerAction;
use midi_conventions::chart::{MERGED, SOURCE};

use super::*;

fn with_data(song: &ProjectState, of: impl Fn(&Item) -> Option<item::KindData>) -> ProjectState {
    let actions: Vec<ProjectAction> = song
        .items
        .all()
        .iter()
        .filter_map(|item| {
            Some(ProjectAction::Item(ItemAction::SetItemData {
                id: item.id,
                data: of(item)?,
            }))
        })
        .collect();
    song.apply_all(&actions).unwrap_or_else(|_| song.clone())
}

pub(crate) fn source(item: &Item) -> Option<&str> {
    match item.data.get(SOURCE) {
        Some(KindValue::Text(text)) => Some(text),
        _ => None,
    }
}

/// `song` with its chart laid again from the text that holds both changes,
/// when a shared document says two people changed it at once ([`MERGED`]): the
/// same song from the same document on every device. None when nobody did.
/// A text that doesn't read leaves the rest as it is.
#[must_use]
pub fn settled(song: &ProjectState) -> Option<ProjectState> {
    song.items.all().iter().find(|item| item.data.contains_key(MERGED))?;
    let text = chart_editing::chart_item(song).and_then(source).map(str::to_owned);
    let song = with_data(song, |item| {
        let mut data = item.data.clone();
        data.remove(MERGED).map(|_| data)
    });
    let laid = text.and_then(|text| {
        let apart = told_apart(&song);
        let counted = apart.chart.document.as_ref().map(|held| chart_document_text::counted(&text, held));
        laid(&apart, counted.unwrap_or(text))
    });
    Some(laid.unwrap_or(song))
}

/// `song` with every bar, chord and section of its typed chart a number of its
/// own: two people each give the next ones to what they put in.
fn told_apart(song: &ProjectState) -> ProjectState {
    let mut fresh = next_id(song);
    let mut song = song.clone();
    let Some(document) = &mut song.chart.document else { return song };
    let mut seen = BTreeSet::new();
    let mut own = |id: &mut u64| {
        while !seen.insert(*id) {
            *id = fresh();
        }
    };
    for section in &mut document.sections {
        own(&mut section.id.0);
    }
    let bars = document.sections.iter_mut().flat_map(|section| &mut section.bars);
    for bar in bars.chain(document.contents.iter_mut().flat_map(|content| &mut content.bars)) {
        own(&mut bar.id.0);
        for event in &mut bar.events {
            if let chart_document::Event::Chord(chord) = event {
                own(&mut chord.id.0);
            }
        }
    }
    song
}

fn laid(song: &ProjectState, text: String) -> Option<ProjectState> {
    let actions = edit(song, &ChartAction::SetChartText { text }).ok()?;
    song.apply_all(&actions).ok()
}

/// The chart's text in the one form every edit leaves it in.
#[must_use]
pub fn written(song: &ProjectState) -> Option<String> {
    Some(text_of(song, &open(song)?))
}

/// `song` with `text` kept as its chart's text wherever `instead_of` was.
#[must_use]
pub fn kept_as(song: &ProjectState, instead_of: &str, text: &str) -> ProjectState {
    with_data(song, |item| {
        let mut data = item.data.clone();
        (source(item)? == instead_of).then(|| {
            data.insert(SOURCE.into(), KindValue::Text(text.to_owned()));
            data
        })
    })
}

/// `one` (both changes done to `base`'s song, `mine` first) with the chart as
/// both left it. `other` is the same done the other way about. None when the
/// two differ in more than the chart, or both changed one place in it: one of
/// the two would be lost.
#[must_use]
pub fn joined(
    base: &ProjectState,
    mine: &ProjectState,
    theirs: &ProjectState,
    one: &ProjectState,
    other: &ProjectState,
) -> Option<ProjectState> {
    if without_chart(one) != without_chart(other) {
        return None;
    }
    let text = word_merge::merge(&written(base)?, &written(mine)?, &written(theirs)?)?;
    laid(one, text)
}

/// `song` without all that is made of its chart's text.
fn without_chart(song: &ProjectState) -> ProjectState {
    let items = song
        .items
        .all()
        .iter()
        .filter(|item| midi_conventions::Role::of(&item.data).is_some_and(is_charts))
        .map(|item| ProjectAction::Item(ItemAction::RemoveItem { id: item.id }));
    let regions = section_regions(&song.marks)
        .into_iter()
        .map(|region| ProjectAction::Marker(MarkerAction::RemoveRegion { id: region.id }));
    let mut bare = song
        .apply_all(&items.chain(regions).collect::<Vec<_>>())
        .unwrap_or_else(|_| song.clone());
    bare.chart = Default::default();
    bare
}

fn is_charts(role: midi_conventions::Role) -> bool {
    matches!(role, midi_conventions::Role::Chart | midi_conventions::Role::ChartPart)
}
