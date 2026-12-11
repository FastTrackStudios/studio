//! Ignition's Macros page, as a console's playback page: stacked rows of
//! what a programmer reaches for (the groups, then their colours, FX,
//! levels, positions and beams), each a strip of big buttons paged left
//! and right. The groups picked in the top row are what a press below
//! paints. Plain values: the rows and their paging.

use crate::desk::Family;

/// A row of the page, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Row {
    Groups,
    Colour,
    Fx,
    Dimmer,
    Position,
    Beam,
}

impl Row {
    pub const ALL: [Row; 6] = [Row::Groups, Row::Colour, Row::Fx, Row::Dimmer, Row::Position, Row::Beam];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Row::Groups => "Groups",
            Row::Colour => "Colour",
            Row::Fx => "FX",
            Row::Dimmer => "Dimmer",
            Row::Position => "Position",
            Row::Beam => "Beam",
        }
    }

    /// The desk family a row paints; none for the groups.
    #[must_use]
    pub fn family(self) -> Option<Family> {
        match self {
            Row::Groups => None,
            Row::Colour => Some(Family::Colour),
            Row::Fx => Some(Family::Fx),
            Row::Dimmer => Some(Family::Level),
            Row::Position => Some(Family::Position),
            Row::Beam => Some(Family::Beam),
        }
    }

    /// How many buttons a page of it shows on a phone.
    #[must_use]
    pub fn per_page(self) -> usize {
        match self {
            Row::Groups | Row::Colour => 5,
            Row::Fx | Row::Dimmer | Row::Position | Row::Beam => 4,
        }
    }
}

/// How many pages `count` buttons take, `per` a page (at least one).
#[must_use]
pub fn pages(count: usize, per: usize) -> usize {
    count.div_ceil(per.max(1)).max(1)
}

/// The page `by` pages on from `page`, held at the first and the last of
/// `count` buttons' pages.
#[must_use]
pub fn step(page: usize, by: isize, count: usize, per: usize) -> usize {
    page.saturating_add_signed(by).min(pages(count, per) - 1)
}

/// The buttons of page `page` (held at the last), as a range of `count`.
#[must_use]
pub fn page_of(page: usize, count: usize, per: usize) -> std::ops::Range<usize> {
    let page = page.min(pages(count, per) - 1);
    let start = page * per.max(1);
    start.min(count)..(start + per.max(1)).min(count)
}
