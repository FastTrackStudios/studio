//! What the engraved page lights while the song plays: the bar playing,
//! washed, and in it the beat slot sounding, the playback cursor (old
//! Studio's stepped cursor, MuseScore's): a translucent blue box over the
//! slash, note or rest that is sounding, a little taller than the staff,
//! jumping to the next slot at its time.
//!
//! It reads one position, seconds on the song's timeline, and nothing
//! about where that came from: the engine's own transport, an outside
//! player followed (Ableton), or a show link all move the same number.
//! The bar is the page's bar that plays then (a repeat's bar on each of
//! its passes); the beat is that bar's last slot the engraver drew that
//! has started, by how far through that pass of the bar the position is.

use chart::{ChartPage, PageBar};
use tool::{Anchor, Geometry, Rect};

use crate::engraving::Word;

/// Ticks a quarter note, as the engraver counts a bar's slots.
const TICKS_PER_QUARTER: f64 = 480.0;
/// How far the cursor reaches past the staff's top and bottom lines, in
/// staff spaces (the engraver's own playback cursor:
/// `layout::chart::playback::OVERSHOOT_SPACES`).
const OVERSHOOT_SPACES: f64 = 0.75;
/// The narrowest the cursor is drawn, in staff spaces: thinner reads as a
/// line (`playback::MIN_WIDTH_SPACES`).
const MIN_WIDTH_SPACES: f64 = 2.0;
/// The room left each side of the slot, in staff spaces.
const PAD_SPACES: f64 = 0.3;

/// What is lit at a position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Playing {
    /// The bar, as the chart numbers it (from 1).
    pub bar: u32,
    /// The bar's box on the page, barline to barline, the staff's height.
    pub bar_rect: Rect,
    /// The slot sounding: its tick in the bar (480 a quarter) and the
    /// cursor's box over it. None for a bar the engraver drew no slot in.
    pub beat: Option<Beat>,
}

/// The beat slot sounding, and the cursor over it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beat {
    /// Where it starts in the bar, ticks (480 a quarter).
    pub tick: u32,
    /// The cursor's box: the slot's, padded, at least two staff spaces
    /// wide, reaching past the staff top and bottom.
    pub rect: Rect,
}

/// What is lit `at` (seconds on the song's timeline) on the page `page`
/// engraved as `geometry`: None before the first bar, after the last, and
/// for a bar not drawn.
#[must_use]
pub fn playing(page: &ChartPage, geometry: &Geometry, at: f64) -> Option<Playing> {
    let bar = page.playing(at)?;
    let id = format!("bar:{}", bar.number);
    let anchor = geometry.get(&id)?;
    let now = tick_in(bar, at)?;
    let beat = geometry
        .children(&id)
        .filter(|slot| slot.kind.as_str() == "beat" && slot.num("tick") <= now)
        .max_by(|a, b| a.num("tick").total_cmp(&b.num("tick")))
        .map(|slot| Beat {
            tick: slot.num("tick") as u32,
            rect: cursor(slot, anchor.rect.h),
        });
    Some(Playing {
        bar: bar.number,
        bar_rect: anchor.rect,
        beat,
    })
}

/// The words being sung `at` on the page `page`, of the lyrics' `words`:
/// each line's last word to have started in the bar playing, or one held
/// into it. Lines a repeat sings in turn are lit one a pass.
#[must_use]
pub fn sung(page: &ChartPage, words: &[Word], at: f64) -> Vec<Rect> {
    let Some(bar) = page.playing(at) else { return Vec::new() };
    let Some(now) = tick_in(bar, at) else { return Vec::new() };
    let beat = now / (TICKS_PER_QUARTER * 4.0 / f64::from(bar.meter.1.max(1)));
    let of = |line: usize| words.iter().filter(move |word| word.line == line);
    let lines = words
        .iter()
        .filter(|word| word.bar == bar.number)
        .map(|word| word.line + 1)
        .max()
        .unwrap_or(1);
    let turn = bar.plays.iter().position(|(start, end)| *start <= at && at < *end).unwrap_or(0);
    let taken = if bar.plays.len() > 1 {
        turn.min(lines - 1)..turn.min(lines - 1) + 1
    } else {
        0..lines
    };
    taken
        .filter_map(|line| {
            let started = of(line)
                .filter(|word| word.bar == bar.number && word.beat <= beat)
                .max_by(|a, b| a.beat.total_cmp(&b.beat));
            let held = || {
                let last = of(line)
                    .filter(|word| word.bar < bar.number)
                    .max_by(|a, b| (a.bar, a.beat).partial_cmp(&(b.bar, b.beat)).unwrap_or(std::cmp::Ordering::Equal))?;
                (last.held && last.bar + 1 == bar.number).then_some(last)
            };
            started.or_else(held).map(|word| word.rect)
        })
        .collect()
}

/// The top of the page to show `at`, over pages whose tops are `tops`: the
/// one with the bar playing, and from half way through the last bar before
/// a turn the one played next (the page over, or back to a repeat's start),
/// so its first notes are in sight before they're due.
#[must_use]
pub fn page_shown(page: &ChartPage, geometry: &Geometry, tops: &[f64], at: f64) -> Option<f64> {
    let top_of = |bar: &PageBar| {
        let rect = geometry.get(&format!("bar:{}", bar.number))?.rect;
        tops.iter().copied().rev().find(|top| *top <= rect.y)
    };
    let bar = page.playing(at)?;
    let (start, end) = pass(bar, at)?;
    let next = || page.playing(end + 1e-6).and_then(top_of);
    if at >= (start + end) / 2.0 {
        next().or_else(|| top_of(bar))
    } else {
        top_of(bar)
    }
}

/// The pass of `bar` that plays `at`: when it starts and ends.
fn pass(bar: &PageBar, at: f64) -> Option<(f64, f64)> {
    bar.plays.iter().copied().find(|(start, end)| *start <= at && at < *end)
}

/// How far into `bar` the position `at` is, ticks (480 a quarter), on the
/// pass of the bar that plays then.
fn tick_in(bar: &PageBar, at: f64) -> Option<f64> {
    let (start, end) = pass(bar, at)?;
    let (beats, unit) = (f64::from(bar.meter.0.max(1)), f64::from(bar.meter.1.max(1)));
    let length = beats * TICKS_PER_QUARTER * 4.0 / unit;
    Some((at - start) / (end - start) * length)
}

/// The cursor over `slot`, on a staff `staff` tall (four staff spaces).
fn cursor(slot: &Anchor, staff: f64) -> Rect {
    let space = staff / 4.0;
    let r = slot.rect;
    let width = (r.w + 2.0 * PAD_SPACES * space).max(MIN_WIDTH_SPACES * space);
    let middle = r.x + r.w / 2.0;
    Rect {
        x: middle - width / 2.0,
        y: r.y - OVERSHOOT_SPACES * space,
        w: width,
        h: r.h + 2.0 * OVERSHOOT_SPACES * space,
    }
}
