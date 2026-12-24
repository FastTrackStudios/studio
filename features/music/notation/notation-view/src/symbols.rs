//! One chord symbol selected in Normal mode: copied, cut, pasted, spelled
//! its other way, or dragged to another beat. What each does to the music
//! is keyflow-lang's ([`keyflow_lang::edit::symbols`]).

use chart::{ChartAction, ChartPage, ChartViewAction, SlotKind};
use keyflow_lang::edit::{Outcome, Pos, Score, respell, symbols};
use tool::{Geometry, Point, Rect};

use crate::gesture::{Editing, Selected};
use crate::modes;
use crate::tools::Context;

/// How far a symbol is dragged before it moves, pixels: a click on a wide
/// one leaves it where it is.
const DRAG_FROM: f64 = 12.0;

std::thread_local! {
    /// The chord symbol last copied, for every chart open; none once notes
    /// are copied after it.
    static KEPT: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// A chord symbol pressed, until the release: where it's written, and where
/// the pointer was.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grabbed {
    from: Pos,
    at: Point,
}

/// Whether `selected` is a beat of `page` with a chord symbol on it.
#[must_use]
pub fn on_page(page: &ChartPage, selected: Selected) -> bool {
    let Selected::Beat { bar, beat } = selected else { return false };
    page.bar(bar).is_some_and(|bar| {
        let on = beat_of(bar.beat_ticks(), beat);
        bar.slots
            .iter()
            .any(|slot| on.contains(&slot.at) && matches!(slot.kind, SlotKind::Chord { .. }))
    })
}

/// The ticks beat `beat` (from 1) takes, each beat `ticks` long.
fn beat_of(ticks: u32, beat: u32) -> std::ops::Range<u32> {
    let from = beat.saturating_sub(1) * ticks;
    from..from + ticks
}

impl Context {
    /// Ticks of a beat of bar `bar` (from 1).
    fn beat_ticks(&self, bar: u32) -> u32 {
        self.page
            .bar(bar)
            .map_or(chart::TICKS_PER_WHOLE / 4, chart::PageBar::beat_ticks)
            .max(1)
    }

    /// The chord symbol on the beat selected, as written, and where. None
    /// with notes selected.
    fn symbol(&self) -> Option<(Pos, String)> {
        let Selected::Beat { bar, beat } = self.editing.selected else {
            return None;
        };
        if !self.input.state.picks.is_empty() {
            return None;
        }
        let score = &self.copied_from()?.score;
        symbols::symbol_in(score, (bar as usize).checked_sub(1)?, &beat_of(self.beat_ticks(bar), beat))
    }

    /// Where a paste goes: the beat selected, or the first bar's first.
    fn paste_at(&self) -> Option<Pos> {
        let (bar, tick) = match self.editing.selected {
            Selected::Beat { bar, beat } => (bar, beat_of(self.beat_ticks(bar), beat).start),
            Selected::Bar(bar) | Selected::Bars { from: bar, .. } => (bar, 0),
            Selected::Nothing | Selected::Section(_) => return None,
        };
        let bar = symbols::written_bar(&self.model.as_deref()?.score, (bar as usize).checked_sub(1)?);
        Some(Pos { bar, tick })
    }

    /// The chart's chord symbols changed by `how`, as one edit.
    fn rewrite(&mut self, how: impl Fn(&mut Score) -> Outcome) -> Option<ChartAction> {
        let model = self.model.clone()?;
        let step = modes::edit(&model, &self.input, |_, score| how(score));
        self.said = step.said;
        step.action
    }

    /// The chord symbol `under` a press at `at`, to be dragged.
    pub(crate) fn grab(&self, geometry: &Geometry, under: &[&str], at: Point) -> Option<Grabbed> {
        let anchor = under
            .iter()
            .filter_map(|id| geometry.get(id))
            .find(|anchor| anchor.kind == "chord" && anchor.num("bar") > 0.0)?;
        let from = modes::pos(&self.model.as_deref()?.score, anchor.num("bar") as u32, anchor.num("tick") as i32);
        Some(Grabbed { from, at })
    }

    /// A chord symbol let go at `at`: moved to the beat there, and that
    /// beat selected.
    pub(crate) fn let_go(&mut self, geometry: &Geometry, grabbed: Grabbed, at: Point) -> Option<ChartAction> {
        if (at.x - grabbed.at.x).hypot(at.y - grabbed.at.y) < DRAG_FROM {
            return None;
        }
        let (bar, tick) = under(geometry, at)?;
        let beat = tick / self.beat_ticks(bar) + 1;
        let score = &self.model.as_deref()?.score;
        let from = Pos {
            bar: symbols::written_bar(score, grabbed.from.bar),
            ..grabbed.from
        };
        let to = Pos {
            bar: symbols::written_bar(score, bar as usize - 1),
            tick: (beat - 1) * self.beat_ticks(bar),
        };
        // On the beat it's in already: where it is.
        if from.bar == to.bar && beat_of(self.beat_ticks(bar), beat).contains(&from.tick) {
            return None;
        }
        let edit = self.rewrite(|score| symbols::carry(score, from, to));
        if edit.is_some() {
            self.editing = Editing {
                selected: Selected::Beat { bar, beat },
                typing: None,
            };
        }
        edit
    }
}

/// How far `at` is from `rect`, a row above or below further than a place
/// along the same one.
fn away(rect: Rect, at: Point) -> f64 {
    let across = (rect.x - at.x).max(at.x - rect.x - rect.w).max(0.0);
    let down = (rect.y - at.y).max(at.y - rect.y - rect.h).max(0.0);
    across + 4.0 * down
}

/// The bar (from 1) nearest `at`, over or under its staff too, and the tick
/// there: between two places drawn, by how far along it is.
fn under(geometry: &Geometry, at: Point) -> Option<(u32, u32)> {
    let bar = geometry
        .of_kind("bar")
        .min_by(|a, b| away(a.rect, at).total_cmp(&away(b.rect, at)))?;
    let number = bar.num("number") as u32;
    let mut places: Vec<(f64, f64)> = geometry
        .of_kind("beat")
        .filter(|slot| slot.num("bar") as u32 == number)
        .map(|slot| (slot.rect.x, slot.num("tick")))
        .collect();
    places.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (beats, unit) = (bar.num("beats"), bar.num("unit"));
    let length = if beats > 0.0 && unit > 0.0 { 1920.0 * beats / unit } else { 1920.0 };
    places.push((bar.rect.x + bar.rect.w, length));
    let next = places.iter().position(|(x, _)| *x > at.x).unwrap_or(places.len() - 1);
    let tick = match next.checked_sub(1).map(|before| (places[before], places[next])) {
        Some(((x, tick), (end, after))) => tick + (after - tick) * ((at.x - x) / (end - x).max(1.0)).clamp(0.0, 1.0),
        None => 0.0,
    };
    let in_whole = tick.clamp(0.0, length - 1.0) / 1920.0;
    (number > 0).then(|| (number, (in_whole * f64::from(chart::TICKS_PER_WHOLE)) as u32))
}

/// `action` on the chord symbol selected in Normal mode: it copied, cut or
/// respelled, or the one copied before pasted. None when it isn't one of
/// these, or no symbol is selected: the notes' or the bars'.
pub fn run(context: &mut Context, action: ChartViewAction) -> Option<Option<ChartAction>> {
    use ChartViewAction as A;
    if context.input.mode().is_input() || context.editing.typing.is_some() {
        return None;
    }
    match action {
        A::ChartCopy | A::ChartCut => {
            let Some((at, token)) = context.symbol() else {
                // Notes copied: they are what's pasted next.
                KEPT.set(None);
                return None;
            };
            let edit = if action == A::ChartCut {
                context.rewrite(|score| symbols::take(score, at))
            } else {
                None
            };
            if edit.is_some() || action == A::ChartCopy {
                context.said = Some(format!("{token} {}", if edit.is_some() { "cut" } else { "copied" }));
            }
            KEPT.set(Some(token));
            Some(edit)
        }
        A::ChartSwap => {
            KEPT.set(None);
            None
        }
        A::ChartPaste => {
            let token = KEPT.with_borrow(Clone::clone)?;
            let Some(at) = context.paste_at() else {
                context.said = Some("Select where to paste".into());
                return Some(None);
            };
            Some(context.rewrite(|score| symbols::put(score, at, &token)))
        }
        A::RespellNote => {
            let (at, _) = context.symbol()?;
            Some(context.rewrite(|score| respell::respell(score, at)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
