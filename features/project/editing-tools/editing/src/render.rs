//! **The render rule**: how a placement's [`Piece`]s become ordinary item
//! actions on one track's edit lane. Every cutting edit (quantize, apply,
//! place, delete, revert, requantize) ends here, once per track of the
//! group, with the same pieces for every track (the group moves
//! phase-locked), so what the document stores is items and nothing else.
//!
//! The rule, ported from the old engine's `render_ops` and `clear_ops`
//! (`engine-edit/src/hit_place.rs:561` and `:733` at `6985ad98f`), is
//! implemented by `slip_dsp::render::render`, a pure function of
//! [`TrackLanes`], the pieces, the span and the [`Joins`], which promises:
//!
//! 1. **Clear**: every edit-lane item that starts inside `span` (or spans
//!    its start by more than a crossfade) is removed over `span`: gone if
//!    it lies inside, else trimmed to what lies either side (the part after
//!    a new item, keeping its fade out). An item that only crossfades into
//!    the span, or out of it, is left alone.
//! 2. **Copy**: each piece is copied from the source-lane items under
//!    `piece.start - reach_back - shift .. piece.end - shift` (one new item
//!    per source item it covers, on the edit lane), placed `shift` later,
//!    its content offset where the source item had that moment.
//! 3. **Fades**: the first piece fades in as the edit lane's item at the
//!    span's start did, the last fades out as the one at its end did, so
//!    the span's seams with what is outside stay as they were. Between two
//!    pieces, the seam is the piece after's `crossfade` (when it says one
//!    longer than 0.1 ms), else the [`Joins`]' crossfade reaching back
//!    before the piece's start. A join between two source items inside one
//!    piece keeps the source's own fades.
//! 4. **Draw**: a piece drawn out (`drawn_to` with `drawn_from`, the wire's
//!    0.3) plays as recorded up to `drawn_from`, then `drawn_from..end`
//!    over `drawn_from..drawn_to` at `(end - from) / (drawn_to - from)`. An
//!    item has one rate, so a drawn item is **two items**: the natural part
//!    at its own rate up to `drawn_from`, and the drawn part from there at
//!    the slower rate (the old engine wrote one item with stretch markers;
//!    `item` has none yet). Every source item under the drawn span is drawn
//!    by the one warp, never the last alone.
//! 5. **Ids**: new items take ids from the caller's `new_id`, in order.
//!
//! The actions are in the order to apply them: removals and trims first,
//! then each piece's new items in time order.

use alloc::{collections::BTreeSet, vec::Vec};

use comping::LaneId;
use item::{Item, ItemId};
use track::TrackId;

pub use crate::placement::Piece;

/// One track's two lanes around an edit, as they are.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackLanes {
    pub track: TrackId,
    /// The lane the cut lands on.
    pub edit_lane: LaneId,
    /// Its items now, in time order.
    pub edit: Vec<Item>,
    /// The source lane's items (the comp the cut is made from), in time order.
    pub source: Vec<Item>,
    /// What every track of the group keeps in phase with where it is
    /// drawn out: one track's source lane, the same for all; empty: none.
    pub guide: Vec<Item>,
    /// The items with an envelope of their own ([`crate::Song::ridden`]).
    pub ridden: BTreeSet<ItemId>,
}

/// How seams are joined.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Joins {
    /// The crossfade at a seam the placement leaves to the host, seconds.
    pub crossfade: f64,
}

impl Default for Joins {
    fn default() -> Self {
        Joins { crossfade: 0.005 }
    }
}

/// A piece's draw: as recorded up to `from` (timeline), then drawn at `rate`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Warp {
    pub from: f64,
    pub rate: f64,
}

impl Warp {
    /// The draw `piece` asks for, if it is drawn past its end from inside
    /// it (`hit_place.rs:710`).
    #[must_use]
    pub fn of(piece: &Piece) -> Option<Warp> {
        let (reach, from) = (piece.drawn_to?, piece.drawn_from?);
        (reach > piece.end + 1e-9 && piece.end > from + 1e-9).then(|| Warp {
            from,
            rate: (piece.end - from) / (reach - from),
        })
    }

    /// Where the moment the recording has at `t` (timeline, undrawn) plays
    /// once drawn.
    #[must_use]
    pub fn at(self, t: f64) -> f64 {
        if t <= self.from {
            t
        } else {
            self.from + (t - self.from) / self.rate
        }
    }
}

/// The longest join treated as a short seam between slices, in seconds.
pub const SEAM_LIMIT: f64 = 0.050;

/// Long fades only partly heard from `start` to `end`, in seconds from the
/// recording's start. These play on the slice's volume line. A complete
/// fade stays editable at its edge, and short joins belong to the cut.
#[must_use]
pub fn partial_fades(source: &item::Item, start: f64, end: f64) -> (bool, bool) {
    const EDGE: f64 = 1e-6;
    let partial = |duration: f64, from: f64, to: f64| {
        duration > SEAM_LIMIT && from < duration - EDGE && to > EDGE && (from.abs() > EDGE || to < duration - EDGE)
    };
    (
        partial(source.fade_in.seconds, start, end),
        partial(source.fade_out.seconds, source.length - end, source.length - start),
    )
}
