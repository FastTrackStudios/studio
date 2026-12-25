//! A chord's fretboard shape typed on its beat: the field starts with the
//! shape its diagram has, and stays open on what can't be read as one. It is
//! written among the chart's own (`\frets = "C x32010, G 320033"`).

use chart::{ChartAction, ChartPage, HeaderField, SlotKind};
use chord_chart::chord::fretboard::{Fretted, Shape, shape_of};

use crate::gesture::{Entry, Selected, Typing};
use crate::modes::Model;
use crate::tools::Context;

/// The chord symbol on the beat selected, its marks left off.
fn chord_on(page: &ChartPage, selected: Selected) -> Option<&str> {
    let (bar, beat) = match selected {
        Selected::Beat { bar, beat } => (bar, beat),
        Selected::Bar(bar) => (bar, 1),
        _ => return None,
    };
    let bar = page.bar(bar)?;
    let from = beat.checked_sub(1)? * bar.beat_ticks();
    let on = from..from + bar.beat_ticks();
    bar.slots.iter().find_map(|slot| match &slot.kind {
        SlotKind::Chord { symbol, .. } if on.contains(&slot.at) => Some(symbol.trim_start_matches(['>', '.', '\''])),
        _ => None,
    })
}

/// The shape `chord`'s diagram has in bar `bar`: its own, else the one found.
fn shape_on(model: &Model, bar: u32, chord: &str, on: Fretted) -> Option<Shape> {
    let chart = &model.chart;
    let key = chart_editing::key_at(&model.text, bar).and_then(|key| chord_chart::Key::parse(&key).ok());
    let key = key.as_ref().or(chart.initial_key.as_ref());
    let mut chords = chart
        .sections
        .iter()
        .flat_map(|section| section.measures())
        .flat_map(|bar| &bar.chords);
    let played = chords.find(|played| played.full_symbol == chord);
    let own = chart.settings.frets().into_iter().find(|(name, shape)| {
        let here = |played: &chord_chart::chart::types::ChordInstance| {
            !played.parsed.root.is_key_relative() || shape.sounds(&played.parsed, key, on)
        };
        name == chord && shape.frets.len() == on.strings().len() && played.is_none_or(here)
    });
    own.map(|(_, shape)| shape)
        .or_else(|| played.and_then(|played| shape_of(&played.parsed, key, on)))
}

impl Context {
    /// The field open on the chord selected, its shape in it and all of it
    /// selected, so that typing replaces it. Shut when no chord is there.
    pub(crate) fn open_frets(&mut self) {
        let shape = self.model.as_deref().zip(chord_on(&self.page, self.editing.selected));
        self.editing.typing = shape.map(|(model, chord)| {
            let on = model.chart.settings.fretboards().unwrap_or(Fretted::Guitar);
            let bar = match self.editing.selected {
                Selected::Beat { bar, .. } | Selected::Bar(bar) => bar,
                _ => 1,
            };
            Typing {
                entry: Entry::Frets,
                text: shape_on(model, bar, chord, on).map(|shape| shape.to_string()).unwrap_or_default(),
                selected: true,
            }
        });
        self.said = self.editing.typing.is_none().then(|| "Select a chord first".into());
    }

    /// The shape typed for the chord selected, written among the chart's own
    /// (blank: the one found again), its diagrams shown if they weren't.
    /// Still typed when it isn't a shape, and what to type said.
    pub(crate) fn put_frets(&mut self, text: &str) -> Option<ChartAction> {
        let model = self.model.clone()?;
        let chord = chord_on(&self.page, self.editing.selected)?.to_owned();
        let settings = &model.chart.settings;
        let on = settings.fretboards().unwrap_or(Fretted::Guitar);
        let strings = on.strings().len();
        let shape = match text.trim() {
            "" => None,
            typed => match Shape::parse(typed).filter(|shape| shape.frets.len() == strings) {
                Some(shape) => Some(shape),
                None => {
                    self.said = Some(format!(
                        "Type a fret for each of the {strings} strings, x silent and 0 open, with dashes past 9: x-10-12-12-11-10"
                    ));
                    return None;
                }
            },
        };
        self.editing.typing = None;
        let had = settings.frets();
        let mut shapes = had.clone();
        match (shapes.iter().position(|(name, _)| *name == chord), shape) {
            (Some(at), Some(shape)) => shapes[at].1 = shape,
            (Some(at), None) => drop(shapes.remove(at)),
            (None, Some(shape)) => shapes.push((chord, shape)),
            (None, None) => {}
        }
        let shown = settings.fretboards().is_none().then(|| ChartAction::SetHeader {
            field: HeaderField::Fretboards,
            value: "guitar".into(),
        });
        if shapes == had {
            return shown;
        }
        self.more.extend(shown);
        let written: Vec<String> = shapes.iter().map(|(name, shape)| format!("{name} {shape}")).collect();
        Some(ChartAction::SetHeader {
            field: HeaderField::Frets,
            value: written.join(", "),
        })
    }
}
