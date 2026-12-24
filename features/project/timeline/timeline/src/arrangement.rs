//! How the arrangement is drawn and paged, beside [`View`](crate::View):
//!
//! - [`ItemStyle`]: items outlined or filled (the old `SESSION_ITEM_STYLE`,
//!   an app option, `options::OUTLINED`). Device state: this machine's
//!   settings file, the same in every window.
//! - [`Page`]: the page of bars a window steps through (the old
//!   `SESSION_PAGE`, `studio-engine/src/page.rs`), and the tracks it frames
//!   down the view. View state: the window's own, never saved.
//! - [`resolve_span`]: what a view frames, from seconds, bars or a
//!   section (the old read `SESSION_SPAN`).
//!
//! [`frame_page`] and [`resolve_span`] are pure: the caller passes the
//! song's bars (the tempo map's) and sections (the marks' regions), so this
//! contract doesn't depend on the tempo map.
//!
//! The old `SESSION_PAGE` also put the edit cursor (and, stopped, the
//! transport) at the page's start: here that's the caller's
//! `set_edit_cursor`, after `set_page`. Its `group` (the template's
//! visibility groups) is resolved to tracks by the caller.

use alloc::{string::String, vec::Vec};

use marker::Region;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

use crate::Range;

/// How items are drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemStyle {
    /// A faint body in the item's colour, the waveform over it in the full
    /// colour, and a line round each item.
    #[default]
    Outlined,
    /// The half-strength block of colour the waveform is read against.
    Filled,
}

/// A page of bars, as the song counts them (no bar 0; a count-in's bars
/// are negative).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Page {
    pub first_bar: i32,
    /// How many bars a page holds, at least 1.
    pub bars: u32,
    /// The tracks it frames down the view; none for every track.
    #[serde(default)]
    pub tracks: Vec<TrackId>,
}

/// How the arrangement is drawn and which page a window is on.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Arrangement {
    #[serde(default)]
    pub item_style: ItemStyle,
    #[serde(default)]
    pub page: Option<Page>,
}

impl Arrangement {
    /// The arrangement after `action`, or why it's refused.
    pub fn apply(&self, action: &ArrangementAction) -> Result<Arrangement, ArrangementError> {
        let mut next = self.clone();
        match action {
            ArrangementAction::SetItemStyle { style } => next.item_style = *style,
            ArrangementAction::SetPage { page } => {
                if let Some(page) = page {
                    if page.bars == 0 {
                        return Err(ArrangementError::NoBars);
                    }
                    if page.first_bar == 0 {
                        return Err(ArrangementError::NoBarZero);
                    }
                }
                next.page.clone_from(page);
            }
            ArrangementAction::ArmTool { tool } if tool.trim().is_empty() => return Err(ArrangementError::NoTool),
            ArrangementAction::ArmTool { .. } => {}
        }
        Ok(next)
    }
}

/// As JSON `{"action": "set_item_style", "style": "filled"}`.
///
/// Covers the old `SESSION_ITEM_STYLE` (set_item_style) and what
/// `SESSION_PAGE` keeps (set_page, with [`frame_page`]'s page).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ArrangementAction {
    /// Draw the arrangement's items in this style.
    SetItemStyle { style: ItemStyle },
    /// Frame a page, or stop paging.
    SetPage {
        #[serde(default)]
        page: Option<Page>,
    },
    /// The arrangement's pointer is tool `tool` (`fts.zoom`, `fts.arrange`,
    /// a tool of yours, by id) until another is armed: what a held key
    /// arms (`z`, the zoom tool), and lets go of. The window's tool host
    /// holds it, not this state.
    ArmTool { tool: String },
}

/// Why an arrangement action, a page or a span was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ArrangementError {
    #[error("a page must hold at least one bar")]
    NoBars,
    #[error("arm which tool? name it by its id (`fts.zoom`)")]
    NoTool,
    #[error("there's no bar 0")]
    NoBarZero,
    #[error("{at} isn't a time")]
    NotATime { at: f64 },
    #[error("there's no section {name} (#{nth})")]
    NoSuchSection { name: String, nth: u32 },
    #[error("from {from} s to {to} s is no span")]
    EmptySpan { from: f64, to: f64 },
}

/// `bar` moved on by `n` bars as the song counts them: no bar 0 (old `page.rs` `add_bars`).
pub const fn add_bars(bar: i32, n: i32) -> i32 {
    let moved = bar.saturating_add(n);
    if bar < 0 && moved >= 0 {
        moved.saturating_add(1)
    } else if bar > 0 && moved <= 0 {
        moved.saturating_sub(1)
    } else {
        moved
    }
}

/// The first bar of the page of `bars` holding `bar`, pages counted from
/// bar 1; a count-in's pages run back from −1 (old `page.rs` `page_of`).
pub const fn page_of(bar: i32, bars: i32) -> i32 {
    let bars = if bars < 1 { 1 } else { bars };
    let into = if bar > 0 {
        bar.saturating_sub(1)
    } else {
        bar.saturating_neg().saturating_sub(1)
    };
    let pages = match into.checked_div(bars) {
        Some(pages) => pages,
        None => 0,
    };
    let start = pages.saturating_mul(bars).saturating_add(1);
    if bar > 0 {
        start
    } else {
        start.saturating_neg().saturating_sub(bars.saturating_sub(1))
    }
}

/// Which page to frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PageAt {
    /// The page holding this bar.
    Bar(i32),
    /// The page holding this moment, in seconds.
    Time(f64),
    /// `by` pages on from the page holding `from` (the window's first bar,
    /// or the edit cursor's).
    Step { from: i32, by: i32 },
}

/// A page worked out: its bars, where they start and end, and what is
/// shown of it (a quarter of a bar either side, so a hit on its first
/// downbeat or the next page's is seen whole).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageFrame {
    pub first_bar: i32,
    pub last_bar: i32,
    pub bars: u32,
    pub from: f64,
    pub to: f64,
    pub shown_from: f64,
    pub shown_to: f64,
}

/// A little of the bars either side of a page is shown too (old `EDGE_OF_A_BAR`).
pub const EDGE_OF_A_BAR: f64 = 0.25;

/// The page of `bars` bars `at` asks for, kept inside the song: not before
/// the bar at 0 s, not after the page holding `last_bar` (the bar the
/// song's end falls in, when it has one). `bar_at` gives the bar a moment
/// is in, `bar_start` the second a bar starts at, as the song counts them.
pub fn frame_page(
    at: PageAt,
    bars: u32,
    last_bar: Option<i32>,
    bar_at: impl Fn(f64) -> i32,
    bar_start: impl Fn(i32) -> f64,
) -> Result<PageFrame, ArrangementError> {
    if bars == 0 {
        return Err(ArrangementError::NoBars);
    }
    let size = i32::try_from(bars).unwrap_or(i32::MAX);
    let first = match at {
        PageAt::Bar(0) => return Err(ArrangementError::NoBarZero),
        PageAt::Bar(bar) => page_of(bar, size),
        PageAt::Time(at) if !at.is_finite() => return Err(ArrangementError::NotATime { at }),
        PageAt::Time(at) => page_of(bar_at(at), size),
        PageAt::Step { from, by } => add_bars(page_of(from, size), by.saturating_mul(size)),
    };
    let mut first = first.max(page_of(bar_at(0.0), size));
    if let Some(end) = last_bar {
        first = first.min(page_of(end, size));
    }
    let after = add_bars(first, size);
    let (from, to) = (bar_start(first), bar_start(after));
    let margin = (to - from) / f64::from(bars) * EDGE_OF_A_BAR;
    Ok(PageFrame {
        first_bar: first,
        last_bar: add_bars(after, -1),
        bars,
        from,
        to,
        shown_from: (from - margin).max(0.0),
        shown_to: to + margin,
    })
}

/// What a view is asked to frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpanAsk {
    /// From one second to another.
    Seconds { from: f64, to: f64 },
    /// From the start of one bar to the end of another, as the song counts them.
    Bars { first: i32, last: i32 },
    /// The `nth` section (from 1) of that name, whatever its case.
    Section { name: String, nth: u32 },
}

/// The span `ask` frames (old `page.rs` `view_span`): seconds as given (a
/// start before 0 is 0), bars in either order from the first's start to the
/// start of the bar after the last, a section by its region.
pub fn resolve_span(ask: &SpanAsk, bar_start: impl Fn(i32) -> f64, sections: &[Region]) -> Result<Range, ArrangementError> {
    match ask {
        SpanAsk::Seconds { from, to } => {
            for at in [*from, *to] {
                if !at.is_finite() {
                    return Err(ArrangementError::NotATime { at });
                }
            }
            if to > from {
                Ok(Range {
                    start: from.max(0.0),
                    end: *to,
                })
            } else {
                Err(ArrangementError::EmptySpan { from: *from, to: *to })
            }
        }
        SpanAsk::Bars { first, last } => {
            if *first == 0 || *last == 0 {
                return Err(ArrangementError::NoBarZero);
            }
            let (start, end) = (bar_start(*first.min(last)), bar_start(add_bars(*first.max(last), 1)));
            Ok(Range { start, end })
        }
        SpanAsk::Section { name, nth } => sections
            .iter()
            .filter(|region| region.name.trim().eq_ignore_ascii_case(name.trim()))
            .nth((*nth).max(1) as usize - 1)
            .map(|region| Range {
                start: region.start,
                end: region.end,
            })
            .ok_or_else(|| ArrangementError::NoSuchSection {
                name: name.clone(),
                nth: (*nth).max(1),
            }),
    }
}

/// The JSON Schema of [`ArrangementAction`].
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(ArrangementAction)
}

#[cfg(test)]
mod tests;
