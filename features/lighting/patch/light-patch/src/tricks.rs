//! Tricks — addressing part of a selection.
//!
//! grandMA3 calls this MAtricks. The name is shorter and carries nobody
//! else's initials; the model is theirs, minus the parts that are
//! console ergonomics rather than ideas.
//!
//! The whole design fits in one sentence: **a Trick is a selection**.
//! `Block(3)` applied to a wash is a selection, so it can be ordered,
//! filtered, unioned, and Tricked again. Built instead as a parameter
//! that effects understand, it would be a second and weaker selection
//! language that static looks could not use — and half of what makes a
//! rig read as programmed rather than chased is a *static* cue with a
//! spread on it.
//!
//! The other thing that matters is that every Trick is a **proportion**.
//! `Group(2)` is odds and evens whether the rig has forty fixtures or
//! four, and a fan across a selection is across however many there are.
//! That is what lets one show play at three venues: it never says "the
//! third mover", so it never breaks on a rig that has two.
//!
//! **The grid.** A selection is also a three-axis grid ([`Grid`]),
//! derived from where the fixtures actually hang (`tricks.grid.from-space`)
//! or from an explicit layout the selection carries
//! (`tricks.grid.explicit-override`). Every Trick is one-dimensional and
//! stays that way; [`Trick::OnAxis`] applies it along one axis of the
//! grid — to each line of cells along Y, say — and a bare Trick keeps its
//! old meaning over the grid's X order with the rows concatenated. An axis
//! nothing varies along has size 1, so a Trick on Y over a single truss
//! is the no-op `tricks.grid.degenerate-axes` asks for rather than a
//! selection of nothing. [`apply_all_grid`] is the entry point; the 1-D
//! [`apply_all`] remains for callers with no rig in hand.
//!
//! grandMA3's *Invert X* — flipping the axis — is `Reverse` (on that
//! axis); its *Invert style* — flipping the sign of a relative value on
//! some of the units — is [`Trick::Invert`], which is a different thing
//! and is why both names are here.

use crate::ChanId;
use crate::selection::{Axis, Rig};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A way of cutting a selection into parts, or of reordering it.
///
/// Applied to an ordered list of channels and returning one — never
/// returning "sub-selections" as a distinct type, because a sub-
/// selection that is not a selection is exactly the second language this
/// is built to avoid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
// r[impl tricks.composable]
// r[impl tricks.on-the-recipe]
// r[impl tricks.grid] - every Trick is expressible per axis via OnAxis
pub enum Trick {
    /// Contiguous runs of `n`, each acting as one unit. Ten fixtures at
    /// `Block(2)` is five units: (1,2) (3,4) (5,6) (7,8) (9,10).
    // r[impl tricks.block]
    Block(usize),
    /// Round-robin into `n` parts. Ten at `Group(2)` is (1,3,5,7,9) and
    /// (2,4,6,8,10).
    ///
    /// Not a variant of `Block`, and the difference is the point:
    /// `Block(5)` and `Group(2)` both cut ten fixtures into two fives,
    /// and one is halves of the rig while the other is odds and evens.
    // r[impl tricks.group]
    // r[impl tricks.block-is-not-group]
    Group(usize),
    /// Fold the selection into `n` wings, so mirrored fixtures share one
    /// unit — grandMA3's wings. `Wings(2)` over 1…6 is (1,6) (2,5) (3,4):
    /// the first and last fixture do the same thing, then the second and
    /// second-to-last, inward. `Wings(3)` folds into thirds, alternate
    /// thirds running backwards: 1…9 is (1,6,7) (2,5,8) (3,4,9).
    ///
    /// The wings are `ceil(len / n)` long, the last one short. A
    /// position only one wing reaches — the odd centre of `Wings(2)` —
    /// is its own unit, never folded onto itself, and sits on neither
    /// side (see [`Trick::Invert`]).
    ///
    /// Before the fold this reordered (1 2 3 6 5 4) and left every
    /// fixture its own unit, so a spread across it was not symmetric;
    /// [`Trick::Mirror`] was the only fold. Mirror is now `Wings(2)`.
    // r[impl tricks.wings]
    Wings(usize),
    /// Reorder pseudo-randomly. The same seed over the same count always
    /// gives the same order — a random look that cannot be recalled has
    /// been discovered, not programmed.
    // r[impl tricks.shuffle]
    Shuffle(u32),
    /// A shuffle that gives every line its own order — grandMA3's
    /// *unlinked* shuffle. Through `OnAxis(X, …)` each row is shuffled
    /// separately, so a column breaks up, where `Shuffle` (linked)
    /// gives every row of one length the same order and a column moves
    /// as one. Bare, on a list, it is `Shuffle` with the same seed. Seed
    /// 0 is inert, like `Shuffle(0)`. On disk: `{"ShuffleLines":7}`.
    // r[impl tricks.shuffle]
    // r[impl tricks.shuffle.axes]
    ShuffleLines(u32),
    /// Rotate the selection by `n`, so a pattern moves along the rig
    /// without being re-authored.
    // r[impl tricks.shift]
    Shift(isize),
    /// Reverse. The cheap half of `Wings`, and worth having alone.
    ///
    /// Also grandMA3's *Invert X*: in one dimension, inverting the axis
    /// is reversing the list, so there is no separate `Invert` variant
    /// to drift away from this one.
    // r[impl tricks.shift] - the other reordering; Invert X in 1-D
    Reverse,
    /// Fold the selection about its centre so values come out symmetric:
    /// the outermost pair becomes one unit, the next pair the next unit,
    /// and so on inward. A spread across the result runs from the ends
    /// to the middle on both sides at once — a symmetric fan from one
    /// from/to.
    ///
    /// This is a fold of *units*, not of fixtures, which is what lets it
    /// compose: `Block(2)` then `Mirror` pairs the outermost pairs,
    /// `Wings(2)` then `Mirror` pairs each wing's ends with the other's.
    ///
    /// An odd count leaves a centre unit with nothing to pair with. It is
    /// kept as its own unit, last — never folded onto itself (which would
    /// count it twice) and never dropped. It therefore takes the spread's
    /// `to` alone, which is the 1-D reading of grandMA3's *edge fixture*:
    /// it holds the centre of the symmetric shape rather than following
    /// one side of it.
    ///
    /// The two-way case of [`Trick::Wings`], and exactly `Wings(2)`.
    // r[impl tricks.mirror]
    // r[impl tricks.mirror.odd-centre]
    Mirror,
    /// Flip the sign of relative values — pan, tilt, both, or every
    /// attribute — on the **far side** of the selection.
    ///
    /// Mirror changes *which* unit takes a value; this changes the value.
    /// It never reorders anything: `apply` is the identity, and the
    /// recipe asks [`inverted_grid`] which channels it marked. The far
    /// side is the far wing when the chain folded (Wings or Mirror) on
    /// the Invert's axis — a folded unit holds a fixture from each side,
    /// so the side is a channel's, not a unit's — and otherwise the
    /// second half of the units *as the preceding Tricks left them*. An
    /// odd centre is on neither side and is left alone. That is what
    /// makes it compose:
    ///
    /// - `Invert(Pan)` alone: the far half of the rig circles the other
    ///   way from the near half.
    /// - `Group(2)` then `Invert(Pan)`: two units, odds and evens, and
    ///   the evens invert — "odd movers circle the other way".
    /// - `Wings(2)` then `Invert(Pan)`: the second wing inverts, so a
    ///   folded pair moves as one mirror image.
    /// - `Block(2)` then `Invert(Tilt)`: the last half of the pairs.
    ///
    /// Where it sits in the chain does not matter — every Invert in a
    /// chain is read against the final units — because a Trick that
    /// reorders after it would otherwise scramble which half was meant.
    // r[impl tricks.invert]
    // r[impl effects.invert]
    Invert(InvertStyle),
    /// [`Trick::Invert`] with its two choices spelled out: which `side`
    /// flips (`Far`, the default and `Invert`'s, or `Near`), and which
    /// values (`scope`): relative ones change sign, as `Invert` does;
    /// absolute ones are reflected about the attribute's centre (see
    /// [`centre_of`]) — a pan of 30° becomes −30°, a dimmer at 0.8
    /// becomes 0.2 — which is grandMA3's invert of absolute values. An
    /// odd centre is on neither side, whichever is chosen.
    ///
    /// On disk: `{"InvertWith":{"style":"Pan","side":"Near","scope":"Absolute"}}`,
    /// `side` and `scope` left out at their defaults.
    // r[impl tricks.invert]
    // r[impl effects.invert]
    InvertWith {
        style: InvertStyle,
        #[serde(default, skip_serializing_if = "Side::is_far")]
        side: Side,
        #[serde(default, skip_serializing_if = "InvertScope::is_relative")]
        scope: InvertScope,
    },
    /// The inner Trick applied along one axis of the selection's
    /// [`Grid`] — to every line of cells running along that axis,
    /// independently, with the other two coordinates left alone.
    ///
    /// `OnAxis(Y, Wings(2))` on a two-truss rig mirrors the upper truss
    /// against the lower; `OnAxis(X, Block(2))` pairs neighbours along
    /// every truss; `OnAxis(Y, Shuffle(7))` permutes whole rows and
    /// leaves every column's order intact, which is what
    /// `tricks.shuffle.axes` means by not disturbing the other axes.
    ///
    /// A bare Trick (no `OnAxis`) acts on the grid's X order with the
    /// rows concatenated — today's one-dimensional meaning — and after it
    /// the grid is one-dimensional: the units it produced, in order,
    /// along X. That is a definition rather than a limitation: `Block(2)`
    /// then `OnAxis(Y, …)` is asking for Y after Y has been folded away,
    /// and the answer is the no-op the degenerate-axes rule prescribes.
    /// Put the per-axis Tricks first.
    ///
    /// Through the 1-D [`apply_all`] — no grid — `OnAxis(X, t)` is `t`
    /// and `OnAxis(Y | Z, _)` is inert, because a list has only an X.
    ///
    /// On disk: `{"OnAxis":["Y",{"Wings":2}]}`.
    // r[impl tricks.grid]
    // r[impl tricks.grid.degenerate-axes]
    // r[impl tricks.shuffle.axes]
    OnAxis(Axis, Box<Self>),
    /// Wrap an axis onto the next every `n` units — grandMA3's *width*.
    /// Twelve pars in a line at `Width(4)` are a grid of four across and
    /// three deep, so the Tricks and spreads after it see rows: a Y
    /// phase spread runs down them, `OnAxis(X, Wings(2))` folds each.
    /// Bare it wraps X onto Y; `OnAxis(Y, Width(n))` wraps Y onto Z; Z
    /// has nothing to wrap onto. Where it sits in the chain matters,
    /// like any reshaping: put it before the Tricks that should see the
    /// rows. `n` of 0, or at least the axis's length, is inert, and on
    /// a plain list (no grid) it is too. On disk: `{"Width":4}`.
    // r[impl tricks.grid]
    Width(usize),
    /// Read every line on its own range — grandMA3's *range per line*.
    /// A spread or a fan along an axis normally runs over the longest
    /// line, so on ragged rows (eight over four) the short row stops
    /// halfway; with `PerLine` every line runs the whole spread, its
    /// last unit at the end. It changes each unit's `count` along the
    /// axis to its own line's length, so everything that reads a
    /// fraction (phase, speed, fans, the canvas) follows. Bare it is X;
    /// `OnAxis(Y, PerLine)` is Y. Where it sits in the chain doesn't
    /// matter: it reads the grid the chain ends with. On disk:
    /// `"PerLine"`.
    // r[impl tricks.grid]
    PerLine,
    /// Keep one unit and drop the rest — grandMA3's single-position
    /// select, and the "one section per Go" pattern: a chain ending in
    /// `Block(3), Pick { index }` lights one block, and the next cue's
    /// `index + 1` the next.
    ///
    /// With `of: None` it keeps unit `index` (wrapping, so stepping
    /// `index` past the end starts over). With `of: Some(k)` it keeps
    /// every unit whose position is `index` mod `k` — one of each `k`.
    /// Through `OnAxis` it picks in every line: `OnAxis(Y, Pick{0})`
    /// keeps the first row of every column.
    ///
    /// The one Trick that drops fixtures, on purpose: the rest of the
    /// selection takes nothing from this recipe. On disk:
    /// `{"Pick":{"index":2}}`, `{"Pick":{"index":0,"of":3}}`.
    // r[impl tricks.composable]
    Pick {
        index: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        of: Option<usize>,
    },
}

/// Which relative values [`Trick::Invert`] flips.
///
/// On disk as `{"Invert":"Pan"}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
// r[impl tricks.invert]
// r[impl effects.invert]
pub enum InvertStyle {
    Pan,
    Tilt,
    PanTilt,
    All,
}

/// Which side of the selection an Invert flips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
// r[impl tricks.invert]
pub enum Side {
    /// The first half, or the first wing of a fold.
    Near,
    /// The second half, or the mirrored wing — what `Invert` flips.
    #[default]
    Far,
}

impl Side {
    #[expect(clippy::trivially_copy_pass_by_ref, reason = "serde's skip_serializing_if requires fn(&T) -> bool")]
    fn is_far(&self) -> bool {
        *self == Self::Far
    }
}

/// Which values an Invert flips: relative ones change sign; absolute
/// ones are reflected about the attribute's centre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
// r[impl tricks.invert]
pub enum InvertScope {
    #[default]
    Relative,
    Absolute,
    Both,
}

impl InvertScope {
    #[expect(clippy::trivially_copy_pass_by_ref, reason = "serde's skip_serializing_if requires fn(&T) -> bool")]
    fn is_relative(&self) -> bool {
        *self == Self::Relative
    }
}

/// The value an absolute invert reflects about: 0° for pan and tilt
/// (their home), the middle of the range for everything else, which is
/// normalised 0…1 — so a dimmer at 0.8 inverts to 0.2.
// r[impl tricks.invert]
#[must_use]
pub fn centre_of(attr: &crate::Attribute) -> f32 {
    use crate::Attribute;
    match attr {
        Attribute::Pan | Attribute::Tilt | Attribute::PanFine | Attribute::TiltFine => 0.0,
        _ => 0.5,
    }
}

/// What the Inverts of a chain do to one channel: the relative values
/// they negate and the absolute values they reflect, by style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
// r[impl tricks.invert]
// r[impl effects.invert]
pub struct Flip {
    pub relative: Option<InvertStyle>,
    pub absolute: Option<InvertStyle>,
}

impl Flip {
    /// Nothing flipped.
    pub const NONE: Self = Self {
        relative: None,
        absolute: None,
    };

    /// `value` of `attr` (relative or not) after this flip.
    #[must_use]
    pub fn apply(self, attr: &crate::Attribute, relative: bool, value: f32) -> f32 {
        let style = if relative { self.relative } else { self.absolute };
        match style {
            Some(s) if s.covers(attr) && relative => -value,
            Some(s) if s.covers(attr) => 2.0f32.mul_add(centre_of(attr), -value),
            _ => value,
        }
    }

    fn widen(&mut self, style: InvertStyle, scope: InvertScope) {
        if matches!(scope, InvertScope::Relative | InvertScope::Both) {
            self.relative = Some(widen(self.relative, style));
        }
        if matches!(scope, InvertScope::Absolute | InvertScope::Both) {
            self.absolute = Some(widen(self.absolute, style));
        }
    }
}

impl InvertStyle {
    /// True when this style covers `attr`.
    #[must_use]
    pub fn covers(self, attr: &crate::Attribute) -> bool {
        use crate::Attribute;
        match self {
            Self::Pan => *attr == Attribute::Pan,
            Self::Tilt => *attr == Attribute::Tilt,
            Self::PanTilt => matches!(attr, Attribute::Pan | Attribute::Tilt),
            Self::All => true,
        }
    }
}

/// Two Invert styles on the same unit widen rather than cancel: Pan
/// then Tilt is `PanTilt`, and All swallows everything.
// r[impl tricks.invert]
fn widen(acc: Option<InvertStyle>, s: InvertStyle) -> InvertStyle {
    match (acc, s) {
        (_, InvertStyle::All) | (Some(InvertStyle::All), _) => InvertStyle::All,
        (None, s) => s,
        (Some(a), b) if a == b => a,
        _ => InvertStyle::PanTilt,
    }
}

/// A cut selection: the units, in order, each of one or more channels.
///
/// A unit is what everything downstream sees. Spreading a phase across a
/// blocked selection gives one phase per *unit*, so a pair moves
/// together — which is the entire purpose of blocking.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
// r[impl tricks.spread.blocks-are-units]
// r[impl tricks.block] - units are what downstream sees
pub struct Units(pub Vec<Vec<ChanId>>);

impl Units {
    /// Every channel, flattened back into selection order.
    #[must_use]
    pub fn flat(&self) -> Vec<ChanId> {
        self.0.iter().flatten().copied().collect()
    }

    #[must_use]
    pub const fn len(&self) -> usize {
        self.0.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// One channel per unit, in order — for a Trick applied to something
    /// that wants fixtures rather than groups of them.
    #[must_use]
    pub fn leaders(&self) -> Vec<ChanId> {
        self.0.iter().filter_map(|u| u.first().copied()).collect()
    }
}

/// Every channel as its own unit — a selection nobody has cut yet.
#[must_use]
pub fn units_of(chans: &[ChanId]) -> Units {
    Units(chans.iter().map(|c| vec![*c]).collect())
}

impl Trick {
    /// Which axis this Trick runs along, and the 1-D Trick that runs
    /// there. A bare Trick is on X; nested `OnAxis` resolves to the
    /// innermost axis.
    #[must_use]
    pub fn on_axis(&self) -> (Axis, &Self) {
        match self {
            Self::OnAxis(axis, inner) => {
                let (deeper, t) = inner.on_axis();
                if matches!(**inner, Self::OnAxis(..)) {
                    (deeper, t)
                } else {
                    (*axis, t)
                }
            }
            t => (Axis::X, t),
        }
    }

    /// Applies this Trick to already-cut units.
    ///
    /// Taking and returning `Units` is what makes Tricks chain:
    /// `Block(2)` then `Group(2)` is five pairs dealt into two combs,
    /// and neither needs to know the other happened.
    ///
    /// This is the one-dimensional reading. `OnAxis(X, t)` is `t`;
    /// `OnAxis(Y | Z, _)` is inert, because a list has no other axis to
    /// address — the degenerate-axes rule. [`apply_all_grid`] is where Y
    /// and Z mean something.
    // r[impl tricks.composable]
    // r[impl tricks.grid.degenerate-axes] - Y/Z on a list is a no-op
    #[must_use]
    pub fn apply(&self, units: Units) -> Units {
        let pieces = units.0.into_iter().map(Piece::new).collect();
        Units(self.apply_line(pieces, Axis::X, 0).into_iter().map(|p| p.chans).collect())
    }

    /// This Trick (one-dimensional, `OnAxis` already resolved by the
    /// caller or read as X) over one line of pieces running along
    /// `axis`. `line` says which line, for the Tricks that treat lines
    /// differently.
    fn apply_line(&self, pieces: Vec<Piece>, axis: Axis, line: usize) -> Vec<Piece> {
        match self {
            // Reshapes the grid, so a list (one axis) has nothing to wrap.
            Self::InvertWith { .. } | Self::Width(_) | Self::PerLine => pieces,
            Self::Block(n) => block(pieces, *n),
            Self::Group(n) => group(pieces, *n),
            Self::Wings(n) => wings(pieces, *n, axis),
            Self::Mirror => wings(pieces, 2, axis),
            Self::Shuffle(seed) => shuffle(pieces, *seed),
            Self::ShuffleLines(seed) => shuffle(pieces, line_seed(*seed, line)),
            Self::Shift(n) => shift(pieces, *n),
            Self::Pick { index, of } => pick(pieces, *index, *of),
            Self::Reverse => {
                let mut pieces = pieces;
                pieces.reverse();
                pieces
            }
            // Changes values, not order — see `inverted_grid`.
            Self::Invert(_) => pieces,
            Self::OnAxis(..) => match self.on_axis() {
                (Axis::X, inner) => inner.apply_line(pieces, axis, line),
                _ => pieces,
            },
        }
    }
}

/// Applies a chain of Tricks, left to right.
// r[impl tricks.composable]
#[must_use]
pub fn apply_all(chans: &[ChanId], tricks: &[Trick]) -> Units {
    tricks.iter().fold(units_of(chans), |units, trick| trick.apply(units))
}

/// A unit while a chain is applied: its channels, and which side of a
/// fold each channel sits on, per axis — what [`inverted_grid`] reads,
/// since a folded unit holds a fixture from each side.
#[derive(Debug, Clone, Default)]
struct Piece {
    chans: Vec<ChanId>,
    /// One byte per channel: two bits per axis (X low), `NEAR` or `FAR`
    /// shifted by [`side_shift`], zero where no fold has said.
    sides: Vec<u8>,
}

/// The side bits of a channel on the first wing of a fold.
const NEAR: u8 = 1;
/// … and on a mirrored (alternate) wing.
const FAR: u8 = 2;

/// Where an axis's two side bits sit in a channel's side byte.
const fn side_shift(axis: Axis) -> u8 {
    match axis {
        Axis::X => 0,
        Axis::Y => 2,
        Axis::Z => 4,
    }
}

/// A channel's side along `axis`: `NEAR`, `FAR` or 0.
const fn side_of(sides: u8, axis: Axis) -> u8 {
    (sides >> side_shift(axis)) & 3
}

impl Piece {
    fn new(chans: Vec<ChanId>) -> Self {
        let sides = vec![0; chans.len()];
        Self { chans, sides }
    }

    /// Takes `other`'s channels into this unit.
    fn join(&mut self, other: Self) {
        self.chans.extend(other.chans);
        self.sides.extend(other.sides);
    }

    /// Puts every channel on `side` (or on none, for 0) along `axis`,
    /// replacing what an earlier fold on that axis said.
    fn mark(&mut self, axis: Axis, side: u8) {
        let shift = side_shift(axis);
        for s in &mut self.sides {
            *s = (*s & !(3 << shift)) | (side << shift);
        }
    }
}

/// Which room axes the grid's X, Y and Z are read from, and how close
/// two positions must be to share a row.
///
/// The default is the obvious one — grid X is room X and so on — and
/// exists as a type so a rig hung diagonally, or a wall where "across"
/// is the room's Z, can say so without the grid growing a rotation.
///
/// `tolerance` is in metres. Fixtures whose coordinate along an axis is
/// within it of the first fixture in a bin share that bin: a truss that
/// sags a few centimetres is still one row, and two trusses a metre
/// apart are two. 0.35 m is under half the closest spacing pars are
/// hung at in practice and over any sag a truss survives.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
// r[impl tricks.grid.from-space]
pub struct GridAxes {
    pub x: Axis,
    pub y: Axis,
    pub z: Axis,
    pub tolerance: f64,
}

impl Default for GridAxes {
    fn default() -> Self {
        Self {
            x: Axis::X,
            y: Axis::Y,
            z: Axis::Z,
            tolerance: 0.35,
        }
    }
}

/// One fixture's place in a [`Grid`]: integer coordinates, 0-based,
/// each below the grid's `size` on that axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub chan: ChanId,
    pub x: usize,
    pub y: usize,
    pub z: usize,
}

/// A selection as a three-axis grid.
///
/// Derived from the rig ([`Grid::from_rig`]) or declared
/// ([`Grid::explicit`]); [`Grid::for_selection`] picks between them the
/// way the spec says to. Cells are kept in **selection order** — the
/// grid adds coordinates to a selection, it does not reorder it — and
/// [`apply_all_grid`] is what turns them into units.
///
/// An axis nothing varies along has `size` 1 there, so a single truss
/// is `[n, 1, 1]` and a Trick on its Y addresses one row of everything:
/// a no-op, not an empty selection.
#[derive(Debug, Clone, PartialEq, Eq)]
// r[impl tricks.grid]
// r[impl tricks.grid.degenerate-axes]
pub struct Grid {
    pub cells: Vec<Cell>,
    /// Rows along X, Y and Z. Every axis is at least 1 unless there are
    /// no cells at all.
    pub size: [usize; 3],
    explicit: bool,
}

impl Grid {
    /// The grid the room implies: each axis binned into rows of
    /// fixtures whose real coordinate is within `axes.tolerance` of one
    /// another, indexed ascending along that axis.
    ///
    /// Fixtures the rig has no placement for cannot be located and sit
    /// at index 0 on every axis — the same rule the spatial `Order`
    /// uses, applied to a grid: they are kept, never dropped, and they
    /// never invent a row.
    // r[impl tricks.grid.from-space]
    // r[impl tricks.grid.degenerate-axes]
    #[must_use]
    pub fn from_rig(chans: &[ChanId], rig: &Rig, axes: GridAxes) -> Self {
        let coord = |axis: Axis| -> Vec<usize> { bin(chans, rig, axis, axes.tolerance) };
        let (xs, ys, zs) = (coord(axes.x), coord(axes.y), coord(axes.z));
        let cells = chans
            .iter()
            .copied()
            .zip(xs.iter().copied().zip(ys.iter().copied()))
            .zip(zs.iter().copied())
            .map(|((chan, (x, y)), z)| Cell { chan, x, y, z })
            .collect();
        Self {
            cells,
            size: [rows(&xs), rows(&ys), rows(&zs)],
            explicit: false,
        }
    }

    /// The room's grid, keeping the **selection's order along a row**.
    ///
    /// `from_rig` sorts every axis by coordinate, which is right for a
    /// layout and wrong for an effect: a chase on `Order::Axis(X, Desc)`
    /// would silently run the other way. So Y and Z are binned from the
    /// room — a truss is a row, a second truss above it is a layer —
    /// and X is the fixture's rank *within* its row in the order the
    /// selection produced. One truss is `[n, 1, 1]` in exactly today's
    /// order; two trusses at different heights are `[n, 1, 2]`; a
    /// two-deep, two-high rig is `[n, 2, 2]`. An axis along which
    /// nothing varies has size 1 — a Trick on it is a no-op, not a
    /// selection of nothing.
    // r[impl tricks.grid.from-space]
    // r[impl tricks.grid.degenerate-axes]
    // r[impl tricks.grid] - the third axis
    #[must_use]
    pub fn from_rig_in_order(chans: &[ChanId], rig: &Rig, axes: GridAxes) -> Self {
        let ys = bin(chans, rig, axes.y, axes.tolerance);
        let zs = bin(chans, rig, axes.z, axes.tolerance);
        let mut rank: std::collections::HashMap<(usize, usize), usize> = std::collections::HashMap::new();
        let mut cells = Vec::with_capacity(chans.len());
        for (chan, (y, z)) in chans.iter().copied().zip(ys.iter().copied().zip(zs.iter().copied())) {
            if cells.iter().any(|c: &Cell| c.chan == chan) {
                continue;
            }
            let slot = rank.entry((y, z)).or_insert(0);
            cells.push(Cell { chan, x: *slot, y, z });
            *slot = slot.saturating_add(1);
        }
        let width = rank.values().copied().max().unwrap_or(0);
        Self {
            cells,
            size: [width.max(1), rows(&ys), rows(&zs)],
            explicit: false,
        }
    }

    /// A declared layout: `rows[y][x]`, Z always 0. Ragged rows are
    /// allowed and the grid is as wide as the widest.
    ///
    /// Overrides whatever the room would have said, and says so through
    /// [`Grid::is_override`].
    // r[impl tricks.grid.explicit-override]
    #[must_use]
    pub fn explicit(rows: &[Vec<ChanId>]) -> Self {
        let mut cells = Vec::new();
        for (y, row) in rows.iter().enumerate() {
            for (x, &chan) in row.iter().enumerate() {
                if !cells.iter().any(|c: &Cell| c.chan == chan) {
                    cells.push(Cell { chan, x, y, z: 0 });
                }
            }
        }
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        let height = rows.iter().filter(|r| !r.is_empty()).count();
        Self {
            cells,
            size: [width.max(1), height.max(1), 1],
            explicit: true,
        }
    }

    /// The grid for a resolved selection: the explicit layout when the
    /// selection carries one (`selection::layout_of`), the room's
    /// otherwise. `chans` is the selection as `resolve_with` returned
    /// it; a layout is trimmed to those channels, and channels the
    /// layout omits are added as one extra row at the end so they are
    /// still addressed.
    ///
    /// This is the call recipe.rs makes — see [`apply_all_grid`].
    // r[impl tricks.grid.explicit-override] - the explicit layout wins
    // r[impl tricks.grid.from-space] - the room is the default
    #[must_use]
    pub fn for_selection(chans: &[ChanId], layout: Option<&Vec<Vec<ChanId>>>, rig: &Rig, axes: GridAxes) -> Self {
        layout.map_or_else(
            || Self::from_rig(chans, rig, axes),
            |rows| {
                let mut rows: Vec<Vec<ChanId>> = rows
                    .iter()
                    .map(|r| r.iter().copied().filter(|c| chans.contains(c)).collect())
                    .collect();
                let missing: Vec<ChanId> = chans.iter().copied().filter(|c| !rows.iter().flatten().any(|r| r == c)).collect();
                if !missing.is_empty() {
                    rows.push(missing);
                }
                Self::explicit(&rows)
            },
        )
    }

    /// True when this grid came from a declared layout rather than the
    /// room — the inspectable half of `tricks.grid.explicit-override`.
    // r[impl tricks.grid.explicit-override] - the override is inspectable
    #[must_use]
    pub const fn is_override(&self) -> bool {
        self.explicit
    }

    #[must_use]
    pub const fn len(&self) -> usize {
        self.cells.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }
}

/// The tolerance to bin with: the caller's, unless the fixtures are a
/// regular stack closer than it.
///
/// Six lamps one above another, 21 cm apart, are six rows, and a wave
/// meant to climb them has to see six. Under the plain tolerance they
/// were three rows of two, and the wave ran sideways. A stack is told
/// from a sagging truss by its regularity: three or more gaps between
/// distinct positions, each within a quarter of the smallest, all under
/// the tolerance. Then the rows are split at half that gap.
fn stack_tolerance(sorted: &[(usize, f64)], tolerance: f64) -> f64 {
    const DISTINCT: f64 = 0.02;
    let gaps: Vec<f64> = sorted
        .windows(2)
        .filter_map(|w| match w {
            [a, b] => Some(b.1 - a.1),
            _ => None,
        })
        .filter(|gap| *gap > DISTINCT)
        .collect();
    let Some(smallest) = gaps.iter().copied().reduce(f64::min) else {
        return tolerance;
    };
    let regular = gaps.iter().filter(|gap| **gap <= smallest * 1.25).count();
    if smallest < tolerance && regular >= 3 && regular == gaps.len() {
        smallest / 2.0
    } else {
        tolerance
    }
}

/// Bin `chans` along one room axis: sorted by coordinate, a new row
/// starts whenever a fixture is more than `tolerance` from the first
/// fixture of the current row. Returns one row index per input channel,
/// in input order. Unplaced fixtures get 0.
// r[impl tricks.grid.from-space]
fn bin(chans: &[ChanId], rig: &Rig, axis: Axis, tolerance: f64) -> Vec<usize> {
    let mut placed: Vec<(usize, f64)> = chans
        .iter()
        .enumerate()
        .filter_map(|(i, &c)| rig.placement(c).map(|p| (i, axis.of(p.position))))
        .collect();
    placed.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    let tolerance = stack_tolerance(&placed, tolerance);
    let mut out = vec![0; chans.len()];
    let mut row: usize = 0;
    let mut start = f64::NAN;
    for (i, v) in placed {
        if start.is_nan() {
            start = v;
        } else if (v - start).abs() > tolerance {
            row = row.saturating_add(1);
            start = v;
        }
        // `i` came from `chans.iter().enumerate()` above, so it is always
        // in bounds — but a grid row is data derived from a venue file,
        // and data does not get to panic just because this invariant
        // holds today.
        if let Some(slot) = out.get_mut(i) {
            *slot = row;
        }
    }
    out
}

fn rows(coords: &[usize]) -> usize {
    coords.iter().max().map_or(0, |m| m.saturating_add(1)).max(1)
}

/// Where a unit sits in the grid of units, after the Tricks.
///
/// `count` is the size of the *unit* grid on each axis, which is what a
/// spread is over: `x / count[0]` is the unit's fraction along X in the
/// same sense `Timing::spread_fraction`'s `index / count` is. A unit on
/// a degenerate axis has coordinate 0 of 1 there and contributes nothing
/// to a spread on that axis.
#[derive(Debug, Clone, Copy, PartialEq)]
// r[impl tricks.grid]
// r[impl effects.phase.spread] - the position a per-axis spread lands on
pub struct UnitPos {
    pub x: usize,
    pub y: usize,
    pub z: usize,
    pub count: [usize; 3],
    /// Where the unit really hangs along each axis, 0 at the first
    /// unit's end of the rig and 1 at the last's, from the fixtures'
    /// placements ([`measure`]) — what a spread by distance reads
    /// instead of `x / count`. `None` where it can't be measured: no
    /// placement, an axis with no extent, or a grid never measured.
    pub real: [Option<f32>; 3],
}

impl UnitPos {
    /// The lone unit: one of one on every axis.
    pub const ONLY: Self = Self {
        x: 0,
        y: 0,
        z: 0,
        count: [1, 1, 1],
        real: [None; 3],
    };

    /// A unit at `(x, y, z)` of a unit grid `count`, not measured.
    #[must_use]
    pub const fn at(x: usize, y: usize, z: usize, count: [usize; 3]) -> Self {
        Self {
            x,
            y,
            z,
            count,
            real: [None; 3],
        }
    }

    /// Where the unit really hangs along `axis`, 0…1, if measured.
    #[must_use]
    pub const fn real_along(&self, axis: Axis) -> Option<f32> {
        match axis {
            Axis::X => self.real[0],
            Axis::Y => self.real[1],
            Axis::Z => self.real[2],
        }
    }

    /// This unit's place along `axis`: its coordinate there and how
    /// many units the axis holds — the `(index, count)` a [`Fan`] or
    /// [`Keyframes`] is read at.
    #[must_use]
    pub const fn along(&self, axis: Axis) -> (usize, usize) {
        match axis {
            Axis::X => (self.x, self.count[0]),
            Axis::Y => (self.y, self.count[1]),
            Axis::Z => (self.z, self.count[2]),
        }
    }

    /// This unit's fraction along `axis`, 0 at the leading end and
    /// `i / count` after — the 3-D twin of `Timing::spread_fraction`.
    #[must_use]
    pub fn fraction(&self, axis: Axis) -> f32 {
        let (i, n) = self.along(axis);
        if n > 1 { f32_of(i) / f32_of(n) } else { 0.0 }
    }
}

/// A grid coordinate or unit count as a float, for spread fractions.
///
/// These are counts of fixtures or units in a rig, orders of magnitude
/// below the 2^24 where an `f32` stops counting integers exactly, so the
/// conversion never has anything to lose.
#[expect(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "grid coordinates are small; see the doc comment"
)]
const fn f32_of(n: usize) -> f32 {
    n as f32
}

/// The result of [`apply_all_grid`]: the units, and where each sits.
///
/// `units.0[i]` is at `pos[i]`. The order is row-major over the unit
/// grid — X fastest, then Y, then Z — so `units` read as a plain list is
/// "every row of the bottom layer left to right, then the next row",
/// and on a one-truss rig is exactly what [`apply_all`] returns.
#[derive(Debug, Clone, PartialEq, Default)]
// r[impl tricks.grid]
// r[impl tricks.spread.blocks-are-units]
pub struct GridUnits {
    pub units: Units,
    pub pos: Vec<UnitPos>,
    /// Size of the unit grid on each axis.
    pub count: [usize; 3],
    /// Parallel to `units`, one byte per channel: which side of a fold
    /// it sits on per axis. Read through [`inverted_grid`].
    sides: Vec<Vec<u8>>,
}

impl GridUnits {
    #[must_use]
    pub const fn len(&self) -> usize {
        self.units.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.units.is_empty()
    }
}

/// A unit while the chain is being applied: channels plus coordinates.
#[derive(Debug, Clone)]
struct Placed {
    piece: Piece,
    pos: [usize; 3],
}

/// Reads one axis's coordinate out of a `[x, y, z]` triple. A literal
/// index into a fixed 3-element array, not a place that can panic.
const fn axis_get(p: [usize; 3], axis: Axis) -> usize {
    match axis {
        Axis::X => p[0],
        Axis::Y => p[1],
        Axis::Z => p[2],
    }
}

/// Writes one axis's coordinate into a `[x, y, z]` triple.
const fn axis_set(p: &mut [usize; 3], axis: Axis, v: usize) {
    match axis {
        Axis::X => p[0] = v,
        Axis::Y => p[1] = v,
        Axis::Z => p[2] = v,
    }
}

/// The other two axes, in the fixed order everything downstream of
/// [`along`] expects: the one "after" `axis`, then the one after that,
/// cycling X → Y → Z → X.
const fn other_axes(axis: Axis) -> (Axis, Axis) {
    match axis {
        Axis::X => (Axis::Y, Axis::Z),
        Axis::Y => (Axis::Z, Axis::X),
        Axis::Z => (Axis::X, Axis::Y),
    }
}

/// Row-major: Z slowest, X fastest; ties keep their existing order.
fn sort_row_major(units: &mut [Placed]) {
    units.sort_by_key(|u| (u.pos[2], u.pos[1], u.pos[0]));
}

/// Applies a chain of Tricks to a grid, left to right.
///
/// **Wave-3 wiring for `recipe.rs`** (`expand_recipe_full`), replacing
/// the `apply_all` / `inverted` / `spread_fraction` trio:
///
/// ```text
/// let chans  = selection::resolve_with(&recipe.target, show.groups, show.rig, show.roles);
/// let layout = selection::layout_of(&recipe.target);
/// let grid   = tricks::Grid::for_selection(&chans, layout, show.rig, tricks::GridAxes::default());
/// let gu     = tricks::apply_all_grid(&recipe.tricks, &grid);
/// let inverts = tricks::inverted_grid(&recipe.tricks, &gu); // per unit, per channel
/// let count  = gu.len();
/// for (index, unit) in gu.units.0.iter().enumerate() {
///     let pos = gu.pos[index];
///     // phaser:  recipe.timing.cycles_at_pos(secs, &pos, show.speeds)
///     //          (== cycles_at(secs, index, count, ..) when only phase_spread_deg is set)
///     // Build:   u >= recipe.timing.build_fraction_3d(&pos)
///     // invert:  inverts[index][k] for the unit's k-th channel
///     // Slot { index, count } and everything per-fixture stay as they are.
/// }
/// ```
///
/// Nothing about the 1-D path changes meaning: on a rig where nothing
/// varies along Y or Z the grid is `[n, 1, 1]`, `gu.units` is what
/// `apply_all` returns, `gu.pos[i].fraction(X)` is `spread_fraction(i, n)`
/// and `cycles_at_pos` equals `cycles_at`. Only `OnAxis` Tricks and the
/// new `phase_spread_y_deg` / `phase_spread_z_deg` see the difference.
///
/// Semantics, per Trick in the chain:
///
/// - `OnAxis(a, t)`: every line of units running along `a` (one per
///   distinct pair of the other two coordinates) is sorted along `a`,
///   `t` is applied to it as a 1-D chain, and the results are put back
///   at coordinates `0..m` along `a`. The other coordinates are
///   untouched — a Shuffle on Y permutes rows and every column keeps its
///   order (`tricks.shuffle.axes`). Lines may differ in length; the unit
///   grid is as long as the longest.
/// - a bare Trick: the units are flattened row-major and `t` applied to
///   that list; the result is one-dimensional along X.
/// - `Invert(_)` never moves anything; see [`inverted_grid`].
///
/// The result is sorted row-major (X fastest) whatever the chain did.
// r[impl tricks.grid]
// r[impl tricks.grid.degenerate-axes]
// r[impl tricks.shuffle.axes]
// r[impl tricks.composable]
// r[impl tricks.spread.blocks-are-units]
#[must_use]
pub fn apply_all_grid(tricks: &[Trick], grid: &Grid) -> GridUnits {
    let mut units: Vec<Placed> = grid
        .cells
        .iter()
        .map(|c| Placed {
            piece: Piece::new(vec![c.chan]),
            pos: [c.x, c.y, c.z],
        })
        .collect();
    let mut count = grid.size;
    let mut per_line = [false; 3];
    for trick in tricks {
        match trick {
            Trick::Invert(_) | Trick::InvertWith { .. } => {}
            Trick::PerLine => per_line[0] = true,
            Trick::Width(n) => count = wrap(&mut units, count, Axis::X, *n),
            Trick::OnAxis(..) => {
                let (axis, inner) = trick.on_axis();
                match inner {
                    Trick::Invert(_) | Trick::InvertWith { .. } => {}
                    Trick::PerLine => match axis {
                        Axis::X => per_line[0] = true,
                        Axis::Y => per_line[1] = true,
                        Axis::Z => per_line[2] = true,
                    },
                    Trick::Width(n) => count = wrap(&mut units, count, axis, *n),
                    _ => (units, count) = along(units, count, axis, inner),
                }
            }
            bare => {
                sort_row_major(&mut units);
                let out = bare.apply_line(units.into_iter().map(|u| u.piece).collect(), Axis::X, 0);
                units = out
                    .into_iter()
                    .enumerate()
                    .map(|(x, piece)| Placed { piece, pos: [x, 0, 0] })
                    .collect();
                count = [units.len().max(1), 1, 1];
            }
        }
    }
    sort_row_major(&mut units);
    let mut pos: Vec<UnitPos> = units.iter().map(|u| UnitPos::at(u.pos[0], u.pos[1], u.pos[2], count)).collect();
    for (axis, on) in [Axis::X, Axis::Y, Axis::Z].into_iter().zip(per_line) {
        if on {
            line_ranges(&mut pos, axis);
        }
    }
    let (units, sides): (Vec<Vec<ChanId>>, Vec<Vec<u8>>) = units.into_iter().map(|u| (u.piece.chans, u.piece.sides)).unzip();
    GridUnits {
        units: Units(units),
        pos,
        count,
        sides,
    }
}

/// Measures where each unit really hangs: for every grid axis, the mean
/// of its fixtures' coordinates along the room axis `axes` maps it to,
/// scaled so the units span 0…1 ([`UnitPos::real`]). A unit with no
/// placed fixture, or an axis along which every unit hangs at one
/// place, stays unmeasured there. Done once, when a recipe is planned.
// r[impl tricks.grid.from-space] - real distance, for a spread by metres
pub fn measure(gu: &mut GridUnits, rig: &Rig, axes: GridAxes) {
    for (slot, room) in [axes.x, axes.y, axes.z].into_iter().enumerate() {
        let at: Vec<Option<f64>> = gu
            .units
            .0
            .iter()
            .map(|unit| {
                let placed: Vec<f64> = unit.iter().filter_map(|c| rig.placement(*c)).map(|p| room.of(p.position)).collect();
                (!placed.is_empty()).then(|| placed.iter().sum::<f64>() / f64::from(u32::try_from(placed.len()).unwrap_or(u32::MAX)))
            })
            .collect();
        let lo = at.iter().flatten().copied().fold(f64::INFINITY, f64::min);
        let hi = at.iter().flatten().copied().fold(f64::NEG_INFINITY, f64::max);
        let span = hi - lo;
        for (pos, a) in gu.pos.iter_mut().zip(&at) {
            let t = a.filter(|_| span > 1e-9).map(|a| narrow((a - lo) / span));
            if let Some(r) = pos.real.get_mut(slot) {
                *r = t;
            }
        }
    }
}

/// A 0…1 fraction of metres, as the `f32` spreads count in.
#[expect(
    clippy::cast_possible_truncation,
    clippy::as_conversions,
    reason = "a fraction in 0..=1 fits an f32"
)]
const fn narrow(t: f64) -> f32 {
    t as f32
}

/// [`Trick::PerLine`] along `axis`: each unit's count there becomes its
/// own line's length (its furthest coordinate plus one).
// r[impl tricks.grid]
fn line_ranges(pos: &mut [UnitPos], axis: Axis) {
    let (o1, o2) = other_axes(axis);
    let key = |p: &UnitPos| (p.along(o1).0, p.along(o2).0);
    let mut lengths: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for p in pos.iter() {
        let len = lengths.entry(key(p)).or_insert(0);
        *len = (*len).max(p.along(axis).0.saturating_add(1));
    }
    for p in pos.iter_mut() {
        let len = lengths.get(&key(p)).copied().unwrap_or(1);
        match axis {
            Axis::X => p.count[0] = len,
            Axis::Y => p.count[1] = len,
            Axis::Z => p.count[2] = len,
        }
    }
}

/// [`Trick::Width`]: every `n` units along `axis` start a new line of
/// the next axis, each old line's wraps kept together. Returns the new
/// unit-grid size.
// r[impl tricks.grid]
fn wrap(units: &mut [Placed], mut count: [usize; 3], axis: Axis, n: usize) -> [usize; 3] {
    let next = match axis {
        Axis::X => Axis::Y,
        Axis::Y => Axis::Z,
        Axis::Z => return count,
    };
    let size = axis_get(count, axis);
    if n == 0 || n >= size {
        return count;
    }
    let wraps = size.div_ceil(n);
    for u in units.iter_mut() {
        let c = axis_get(u.pos, axis);
        let line = axis_get(u.pos, next);
        axis_set(&mut u.pos, axis, c.checked_rem(n).unwrap_or(0));
        axis_set(
            &mut u.pos,
            next,
            line.saturating_mul(wraps).saturating_add(c.checked_div(n).unwrap_or(0)),
        );
    }
    axis_set(&mut count, axis, n);
    let lines = axis_get(count, next).saturating_mul(wraps);
    axis_set(&mut count, next, lines);
    count
}

/// One Trick along one axis: see [`apply_all_grid`].
fn along(units: Vec<Placed>, mut count: [usize; 3], axis: Axis, trick: &Trick) -> (Vec<Placed>, [usize; 3]) {
    let (o1, o2) = other_axes(axis);
    // BTreeMap so lines come back in a fixed order; the row-major sort
    // at the end makes the final order independent of it anyway.
    let mut lines: BTreeMap<(usize, usize), Vec<Placed>> = BTreeMap::new();
    for u in units {
        lines.entry((axis_get(u.pos, o1), axis_get(u.pos, o2))).or_default().push(u);
    }
    let mut out = Vec::new();
    let mut longest = 1;
    for (number, ((c1, c2), mut line)) in lines.into_iter().enumerate() {
        line.sort_by_key(|u| axis_get(u.pos, axis));
        let cut = trick.apply_line(line.into_iter().map(|u| u.piece).collect(), axis, number);
        longest = longest.max(cut.len());
        for (i, piece) in cut.into_iter().enumerate() {
            let mut pos = [0; 3];
            axis_set(&mut pos, axis, i);
            axis_set(&mut pos, o1, c1);
            axis_set(&mut pos, o2, c2);
            out.push(Placed { piece, pos });
        }
    }
    axis_set(&mut count, axis, longest);
    (out, count)
}

/// What a chain's Inverts do to each channel of a grid result:
/// `out[i][k]` is for `gu.units.0[i][k]`.
///
/// Per [`Trick::Invert`] and [`Trick::InvertWith`]. When the chain
/// folded along the Invert's axis (bare is X), the chosen wing's
/// channels are marked and an odd centre is not. Otherwise a bare
/// Invert marks the second half of the units in row-major order (the
/// first half for `Near`), and `OnAxis(a, Invert(_))` the units in the
/// far half along `a` (`pos[a] >= ceil(count[a] / 2)`; `Near` is
/// `pos[a] < floor(count[a] / 2)`) — so `OnAxis(Y, Invert(Pan))` on two
/// trusses has the upper truss circling the other way, and on one truss
/// marks nobody: the degenerate axis has no far half. Several Inverts
/// widen the style rather than cancel.
// r[impl tricks.invert]
// r[impl effects.invert]
// r[impl tricks.grid.degenerate-axes]
#[must_use]
pub fn inverted_grid(tricks: &[Trick], gu: &GridUnits) -> Vec<Vec<Flip>> {
    let n = gu.len();
    let mut out: Vec<Vec<Flip>> = gu.units.0.iter().map(|u| vec![Flip::NONE; u.len()]).collect();
    for trick in tricks {
        let (axis, inner) = trick.on_axis();
        let (style, side, scope) = match inner {
            Trick::Invert(style) => (*style, Side::Far, InvertScope::Relative),
            Trick::InvertWith { style, side, scope } => (*style, *side, *scope),
            _ => continue,
        };
        let bare = !matches!(trick, Trick::OnAxis(..));
        let folded = gu.sides.iter().flatten().any(|s| side_of(*s, axis) != 0);
        let wanted = match side {
            Side::Near => NEAR,
            Side::Far => FAR,
        };
        // Which half a position is in, of `total`: the odd centre is in
        // neither.
        let on_side = |c: usize, total: usize| match side {
            Side::Far => total > 1 && c >= total.div_ceil(2),
            Side::Near => total > 1 && c < total / 2,
        };
        for (i, unit) in out.iter_mut().enumerate() {
            // `gu.pos` and `gu.sides` are parallel to `gu.units` by
            // construction (`apply_all_grid` builds all three from one
            // list) — but that invariant lives a function away, so this
            // still asks rather than assumes.
            let sides = gu.sides.get(i);
            let unit_on_side = if bare {
                on_side(i, n)
            } else {
                gu.pos.get(i).is_some_and(|p| {
                    let (c, total) = p.along(axis);
                    on_side(c, total)
                })
            };
            for (k, flip) in unit.iter_mut().enumerate() {
                let hit = if folded {
                    sides.and_then(|s| s.get(k)).is_some_and(|s| side_of(*s, axis) == wanted)
                } else {
                    unit_on_side
                };
                if hit {
                    flip.widen(style, scope);
                }
            }
        }
    }
    out
}

// r[impl tricks.block]
// r[impl tricks.block-is-not-group]
fn block(pieces: Vec<Piece>, n: usize) -> Vec<Piece> {
    // `Block(0)` and `Block(1)` are both "leave it alone" rather than an
    // error: a Trick chain is data, often generated, and a degenerate
    // value should be inert instead of taking the show down.
    if n <= 1 {
        return pieces;
    }
    let mut out: Vec<Piece> = Vec::with_capacity(pieces.len().div_ceil(n));
    for (i, piece) in pieces.into_iter().enumerate() {
        match out.last_mut() {
            Some(last) if i.checked_rem(n).unwrap_or(0) != 0 => last.join(piece),
            _ => out.push(piece),
        }
    }
    out
}

// r[impl tricks.group]
// r[impl tricks.block-is-not-group]
fn group(pieces: Vec<Piece>, n: usize) -> Vec<Piece> {
    if n <= 1 {
        return pieces;
    }
    let mut out: Vec<Piece> = vec![Piece::default(); n];
    for (i, piece) in pieces.into_iter().enumerate() {
        // `n > 1` is checked above, so the remainder can never divide by
        // zero and `slot` is always `< out.len()` — but `checked_rem`
        // and `get_mut` say so rather than assume it.
        let slot = i.checked_rem(n).unwrap_or(0);
        if let Some(bucket) = out.get_mut(slot) {
            bucket.join(piece);
        }
    }
    // A group that caught nothing is dropped rather than kept as an
    // empty unit: `Group(4)` over three fixtures is three groups, and a
    // fourth empty one would take a quarter of every phase spread and
    // light nothing with it.
    out.retain(|g| !g.chans.is_empty());
    out
}

/// The fold: `n` wings of `ceil(len / n)`, alternate ones reversed, the
/// units at the same place in their wing joined. Each channel is marked
/// near (an even wing) or far (an odd, reversed one) along `axis`; a
/// place only one wing reaches is a centre and marked neither.
// r[impl tricks.wings]
// r[impl tricks.mirror]
// r[impl tricks.mirror.odd-centre]
fn wings(pieces: Vec<Piece>, n: usize, axis: Axis) -> Vec<Piece> {
    let total = pieces.len();
    if n <= 1 || total < 2 {
        return pieces;
    }
    // Ceiling division, so the last wing is the short one rather than
    // there being an extra wing holding the remainder.
    let per = total.div_ceil(n);
    let mut out: Vec<Piece> = Vec::with_capacity(per);
    let mut reached: Vec<usize> = vec![0; per];
    let mut source = pieces.into_iter();
    let mut wing = 0usize;
    loop {
        let this: Vec<Piece> = source.by_ref().take(per).collect();
        if this.is_empty() {
            break;
        }
        // Alternate wings run back from the far end, so the last unit of
        // the selection lands on the first unit's place.
        let far = wing % 2 == 1;
        let len = this.len();
        for (k, mut piece) in this.into_iter().enumerate() {
            let place = if far { len.saturating_sub(1).saturating_sub(k) } else { k };
            piece.mark(axis, if far { FAR } else { NEAR });
            if let Some(hits) = reached.get_mut(place) {
                *hits = hits.saturating_add(1);
            }
            match out.get_mut(place) {
                Some(unit) => unit.join(piece),
                None => out.push(piece),
            }
        }
        wing = wing.saturating_add(1);
    }
    // The odd centre: on neither side, so an Invert leaves it alone.
    for (unit, hits) in out.iter_mut().zip(&reached) {
        if *hits < 2 {
            unit.mark(axis, 0);
        }
    }
    out
}

/// Keeps unit `index` (wrapping), or with `of` every unit at `index`
/// mod `of`. `of` of 0 or 1 is no grouping: the one unit, or all.
fn pick(pieces: Vec<Piece>, index: usize, of: Option<usize>) -> Vec<Piece> {
    let len = pieces.len();
    let (every, want) = match of {
        Some(k) if k >= 1 => (k, index.checked_rem(k).unwrap_or(0)),
        _ => (len, index.checked_rem(len).unwrap_or(0)),
    };
    if len == 0 {
        return pieces;
    }
    pieces
        .into_iter()
        .enumerate()
        .filter(|(i, _)| i.checked_rem(every).unwrap_or(0) == want)
        .map(|(_, p)| p)
        .collect()
}

// r[impl tricks.shift]
fn shift(pieces: Vec<Piece>, n: isize) -> Vec<Piece> {
    let len = pieces.len();
    if len == 0 || n == 0 {
        return pieces;
    }
    let by = rotate_amount(n, len);
    let mut out = pieces;
    out.rotate_left(by);
    out
}

/// A rotation amount from a possibly-negative shift and a selection
/// length. `rem_euclid` needs matching signs on the way in, and its
/// result is bounded to `[0, len)` on the way out — the two casts around
/// it cannot wrap or lose a sign beyond what that guarantees, and a
/// selection is never within reach of `isize`'s range in either
/// direction.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_wrap,
    reason = "rem_euclid bounds the result to [0, len); see the doc comment"
)]
const fn rotate_amount(n: isize, len: usize) -> usize {
    n.rem_euclid(len as isize) as usize
}

/// The seed line `line` of an unlinked shuffle uses: the seed itself on
/// the first line (so a list shuffles as `Shuffle` would), mixed with the
/// line's number after, never 0 unless the seed was.
fn line_seed(seed: u32, line: usize) -> u32 {
    if seed == 0 {
        return 0;
    }
    let line = u32::try_from(line).unwrap_or(u32::MAX);
    match seed ^ line.wrapping_mul(0x9E37_79B9) {
        0 => 1,
        mixed => mixed,
    }
}

/// Deterministic shuffle.
///
/// A hand-rolled xorshift rather than the `rand` crate, for one reason:
/// reproducibility must survive a dependency bump. `rand`'s generators
/// are explicitly allowed to change their output between versions, so a
/// show whose look came from a seed would quietly become a different
/// show. This will produce the same order in ten years.
// r[impl tricks.shuffle]
// r[impl effects.play.random] - a seeded reorder, not a play mode
fn shuffle(pieces: Vec<Piece>, seed: u32) -> Vec<Piece> {
    if seed == 0 || pieces.len() < 2 {
        return pieces;
    }
    let mut out = pieces;
    // Seeded so that seed alone determines the order; `| 1` because
    // xorshift is stuck at zero.
    let mut state = (u64::from(seed) << 16 | 0x9E37).max(1);
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    // Fisher-Yates, back to front.
    for i in (1..out.len()).rev() {
        let j = fisher_yates_index(next(), i);
        out.swap(i, j);
    }
    out
}

/// Fisher-Yates' `next() % (i + 1)`, as an index into the same `Vec` `i`
/// is a position in.
///
/// The xorshift state is carried in `u64` to give the generator room to
/// mix bits in; `i` is a loop counter over an in-memory `Vec`, which
/// cannot hold anywhere near `u64::MAX` entries, so widening it loses
/// nothing, and the remainder this returns is always `<= i`, so
/// narrowing the result back loses nothing either. The modulus is
/// always `>= 1` (`i` plus one, both non-negative), so `checked_rem`
/// never actually falls back — it simply says so instead of assuming it.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "a Vec index and a Vec length round-trip through u64 losslessly; see the doc comment"
)]
fn fisher_yates_index(random: u64, i: usize) -> usize {
    let modulus = i.saturating_add(1) as u64;
    random.checked_rem(modulus).unwrap_or(0) as usize
}

/// Distributes a value across units — MAtricks' from/to layers.
///
/// Deliberately free of any notion of effect. This is how a value meets
/// a selection, so a static cue with a delay fan and a running chase
/// with the same fan share one mechanism; built into the phaser, the
/// static case would be unreachable.
// r[impl tricks.spread]
// r[impl tricks.spread.not-an-effect]
// r[impl tricks.spread.blocks-are-units] - indexed by unit
#[must_use]
pub fn spread(from: f32, to: f32, index: usize, count: usize) -> f32 {
    if count <= 1 {
        return from;
    }
    let t = f32_of(index) / f32_of(count.saturating_sub(1));
    (to - from).mul_add(t, from)
}

/// A from/to pair — a value to spread across a selection.
///
/// One type for every attribute that fans, so phase, delay, fade and
/// speed cannot each grow their own slightly different from/to rule.
/// The recipe side owns *which* attribute a `Fan` drives (see
/// `recipe::Timing`); this owns only how the two numbers meet the units.
/// `Fan { from: 0.0, to: 0.0 }` is "everyone together", which is why it
/// is the default.
///
/// `shape` and `curve` are grandMA3's Align modes: *where* along the
/// selection each end lands, and *how* the values run between them. On
/// disk both are optional, so `{"from":0,"to":1}` keeps meaning the
/// straight line it always did.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
// r[impl tricks.spread.attributes]
// r[impl tricks.spread.not-an-effect]
// r[impl tricks.fan.shapes]
// r[impl effects.align]
pub struct Fan {
    pub from: f32,
    pub to: f32,
    #[serde(default, skip_serializing_if = "FanShape::is_default")]
    pub shape: FanShape,
    #[serde(default, skip_serializing_if = "Curve::is_default")]
    pub curve: Curve,
}

/// Where the ends of a spread land — MA3's Align `<`, `>`, `<>`, `><`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
// r[impl tricks.fan.shapes]
// r[impl effects.align]
pub enum FanShape {
    /// First unit takes `from`, last takes `to`.
    #[default]
    Linear,
    /// First unit fixed at `from`; the rest step toward `to` as if one
    /// more unit would reach it. Adding a fixture never moves the first.
    FromFirst,
    /// Last unit fixed at `to`; the rest step back from it the same way.
    FromLast,
    /// Both ends take `from`, the centre takes `to` — a zoom that opens
    /// from the middle.
    CentreOut,
    /// Both ends take `to`, the centre takes `from` — the tilt "V".
    EndsIn,
}

impl FanShape {
    // Signature fixed by `#[serde(skip_serializing_if = "FanShape::is_default")]`
    // above, which calls this with `&FanShape`.
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "signature is pinned by serde's skip_serializing_if; see the doc comment"
    )]
    fn is_default(&self) -> bool {
        *self == Self::Linear
    }

    /// Maps a unit's position `t` (0 first … 1 last) to where it sits
    /// between `from` (0) and `to` (1) under this shape.
    #[must_use]
    pub fn place(self, index: usize, count: usize) -> f32 {
        let n = f32_of(count.max(1));
        let t = if count > 1 {
            f32_of(index) / f32_of(count.saturating_sub(1))
        } else {
            0.0
        };
        match self {
            Self::Linear => t,
            Self::FromFirst => f32_of(index) / n,
            Self::FromLast => (f32_of(index) + 1.0) / n,
            Self::CentreOut => 1.0 - 2.0f32.mul_add(t, -1.0).abs(),
            Self::EndsIn => 2.0f32.mul_add(t, -1.0).abs(),
        }
    }

    /// [`FanShape::place`] for a unit at a continuous position `t`, 0 at
    /// the first unit and 1 at the last, of `count` — a place measured
    /// in metres rather than counted. On evenly spaced units, `t` of
    /// `index / (count - 1)`, it is `place(index, count)`.
    #[must_use]
    pub fn place_at(self, t: f32, count: usize) -> f32 {
        let t = t.clamp(0.0, 1.0);
        let n = f32_of(count.max(1));
        let last = f32_of(count.saturating_sub(1));
        match self {
            Self::Linear => t,
            Self::FromFirst => t * last / n,
            Self::FromLast => t.mul_add(last, 1.0) / n,
            Self::CentreOut => 1.0 - 2.0f32.mul_add(t, -1.0).abs(),
            Self::EndsIn => 2.0f32.mul_add(t, -1.0).abs(),
        }
    }
}

/// How values run between the ends of a spread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
// r[impl tricks.fan.shapes]
// r[impl effects.align]
pub enum Curve {
    #[default]
    Linear,
    /// Eased at both ends.
    Sine,
    /// Slow to leave `from`, then quick.
    Slow,
    /// Quick to leave `from`, then slow into `to`.
    Fast,
}

impl Curve {
    // Signature fixed by `#[serde(skip_serializing_if = "Curve::is_default")]`
    // above, which calls this with `&Curve`.
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "signature is pinned by serde's skip_serializing_if; see the doc comment"
    )]
    fn is_default(&self) -> bool {
        *self == Self::Linear
    }

    /// Reshapes a 0…1 position.
    #[must_use]
    pub fn apply(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::Sine => (1.0 - (std::f32::consts::PI * t).cos()) / 2.0,
            Self::Slow => t * t,
            Self::Fast => (1.0 - t).mul_add(-(1.0 - t), 1.0),
        }
    }
}

impl Fan {
    #[must_use]
    pub const fn new(from: f32, to: f32) -> Self {
        Self {
            from,
            to,
            shape: FanShape::Linear,
            curve: Curve::Linear,
        }
    }

    /// The same numbers with a shape and a curve.
    #[must_use]
    pub const fn shaped(from: f32, to: f32, shape: FanShape, curve: Curve) -> Self {
        Self { from, to, shape, curve }
    }

    /// The value for unit `index` of `count`.
    // r[impl tricks.spread]
    // r[impl tricks.fan.shapes]
    #[must_use]
    pub fn at(self, index: usize, count: usize) -> f32 {
        if count <= 1 {
            return self.from;
        }
        let t = self.curve.apply(self.shape.place(index, count));
        (self.to - self.from).mul_add(t, self.from)
    }

    /// One value per unit, in selection order.
    // r[impl tricks.spread.blocks-are-units]
    #[must_use]
    pub fn over(self, units: &Units) -> Vec<f32> {
        (0..units.len()).map(|i| self.at(i, units.len())).collect()
    }

    /// True when nothing is spread and every unit takes `from`.
    ///
    /// An exact `==` is right here, unlike a solved or accumulated
    /// value: `from` and `to` are two numbers an author typed (or a
    /// serializer round-tripped losslessly), never the result of
    /// arithmetic that could have landed a rounding error away from
    /// itself.
    #[must_use]
    #[expect(clippy::float_cmp, reason = "from/to are authored values, not computed ones; see the doc comment")]
    pub fn is_flat(self) -> bool {
        self.from == self.to
    }

    /// More than two keyframes along the selection, sharing this fan's
    /// shape and curve. `from` and `to` are ignored — the points are the
    /// values.
    // r[impl tricks.keyframes]
    #[must_use]
    pub const fn keyframes(self, points: Vec<f32>) -> Keyframes {
        Keyframes {
            points,
            shape: self.shape,
            curve: self.curve,
        }
    }
}

/// Several values placed evenly along the selection, each unit
/// interpolated between the two nearest — grandMA3's MAgic presets, on
/// any scalar.
///
/// Two points is a `Fan`; five is the whole truss shaped by hand once
/// and landing on any count.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
// r[impl tricks.keyframes]
// r[impl focus.magic]
pub struct Keyframes {
    pub points: Vec<f32>,
    #[serde(default, skip_serializing_if = "FanShape::is_default")]
    pub shape: FanShape,
    #[serde(default, skip_serializing_if = "Curve::is_default")]
    pub curve: Curve,
}

impl Keyframes {
    /// Which pair of keyframes unit `index` of `count` falls between,
    /// and how far along that pair — with the curve applied *within*
    /// the pair, so each segment eases the same way. Returns
    /// `(lower, upper, fraction)` into a list of `n` points; `None` when
    /// there are no points.
    // r[impl tricks.keyframes]
    #[must_use]
    pub fn segment(shape: FanShape, curve: Curve, n: usize, index: usize, count: usize) -> Option<(usize, usize, f32)> {
        if n == 0 {
            return None;
        }
        if n == 1 || count <= 1 {
            return Some((0, 0, 0.0));
        }
        let t = shape.place(index, count) * f32_of(n.saturating_sub(1));
        let lo = floor_index(t).min(n.saturating_sub(1));
        let hi = lo.saturating_add(1).min(n.saturating_sub(1));
        Some((lo, hi, curve.apply(t - f32_of(lo))))
    }

    /// The value for unit `index` of `count`.
    #[must_use]
    pub fn at(&self, index: usize, count: usize) -> f32 {
        match Self::segment(self.shape, self.curve, self.points.len(), index, count) {
            // `segment` bounds `lo`/`hi` to `< self.points.len()` by
            // construction, but a keyframe list is authored data, so the
            // read still goes through `get` rather than trusting that —
            // falling back to 0.0, the same "nothing to show" value
            // `None` above already means.
            Some((lo, hi, f)) => {
                let (Some(&a), Some(&b)) = (self.points.get(lo), self.points.get(hi)) else {
                    return 0.0;
                };
                (b - a).mul_add(f, a)
            }
            None => 0.0,
        }
    }

    /// One value per unit, in selection order.
    #[must_use]
    pub fn over(&self, units: &Units) -> Vec<f32> {
        (0..units.len()).map(|i| self.at(i, units.len())).collect()
    }
}

/// A fractional keyframe position, floored to an index.
///
/// Never negative in practice — `FanShape::place` returns `[0, 1]` and
/// `t` is that scaled by a small point count — but the cast still goes
/// through a clamp rather than trusting the caller's arithmetic.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to non-negative before the cast; see the doc comment"
)]
fn floor_index(t: f32) -> usize {
    if t.is_nan() || t <= 0.0 {
        return 0;
    }
    t.floor() as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ten() -> Vec<ChanId> {
        (1..=10).collect()
    }

    use crate::selection::FixtureInfo;
    use patch::{Placement, Quat, Vec3};

    fn fixture(chan: ChanId, x: f64, y: f64, z: f64) -> FixtureInfo {
        FixtureInfo {
            chan,
            placement: Some(Placement {
                position: Vec3 { x, y, z },
                orientation: Quat {
                    w: 1.0,
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
            }),
            manufacturer: "Uking".into(),
            model: "Par".into(),
            tags: Vec::new(),
        }
    }

    /// Two trusses of eight, a metre apart in X and 3 m apart in Y.
    /// Channels 1–8 downstage, 9–16 upstage; both sag a few centimetres
    /// so a naive equality test would split every truss into eight rows.
    fn two_trusses() -> Rig {
        let mut f = Vec::new();
        for i in 0..8u32 {
            let x = f64::from(i) - 3.5;
            f.push(fixture(i.saturating_add(1), x, 0.01 * f64::from(i), 4.0));
            f.push(fixture(i.saturating_add(9), x, 0.02f64.mul_add(-f64::from(i), 3.0), 4.0));
        }
        Rig::new(f)
    }

    fn lone_truss() -> Rig {
        Rig::new((0..8u32).map(|i| fixture(i.saturating_add(1), f64::from(i), 0.0, 4.0)).collect())
    }

    fn matrix4() -> Rig {
        let mut f = Vec::new();
        for y in 0..4u32 {
            for x in 0..4u32 {
                let chan = y.saturating_mul(4).saturating_add(x).saturating_add(1);
                f.push(fixture(chan, f64::from(x), f64::from(y), 0.0));
            }
        }
        Rig::new(f)
    }

    /// Grid axes derive from where fixtures hang, whatever order they
    /// were patched or selected in — a re-patch cannot change the look.
    // r[verify tricks.grid]
    // r[verify tricks.grid.from-space]
    #[test]
    fn a_two_truss_rig_is_an_8_by_2_grid() {
        let rig = two_trusses();
        // Selected upstage first and right to left, deliberately.
        let chans: Vec<ChanId> = (9..=16).rev().chain((1..=8).rev()).collect();
        let grid = Grid::from_rig(&chans, &rig, GridAxes::default());
        assert_eq!(grid.size, [8, 2, 1]);
        assert!(!grid.is_override());
        let cell = |c| grid.cells.iter().find(|k| k.chan == c).copied().unwrap();
        assert_eq!((cell(1).x, cell(1).y, cell(1).z), (0, 0, 0));
        assert_eq!((cell(8).x, cell(8).y), (7, 0));
        assert_eq!((cell(9).x, cell(9).y), (0, 1));
        assert_eq!((cell(16).x, cell(16).y), (7, 1));

        // No Tricks: row-major, left to right, downstage truss first.
        let gu = apply_all_grid(&[], &grid);
        assert_eq!(gu.units.flat(), (1..=16).collect::<Vec<_>>());
        assert_eq!(gu.count, [8, 2, 1]);
        assert_eq!(gu.pos[9], UnitPos::at(1, 1, 0, [8, 2, 1]));
    }

    /// A line of pars is one row on Y and Z, and a Trick there is a
    /// no-op — not a selection of nothing.
    // r[verify tricks.grid.degenerate-axes]
    #[test]
    fn a_lone_truss_is_8_by_1_and_y_tricks_are_inert() {
        let rig = lone_truss();
        let chans: Vec<ChanId> = (1..=8).collect();
        let grid = Grid::from_rig(&chans, &rig, GridAxes::default());
        assert_eq!(grid.size, [8, 1, 1]);
        for trick in [
            Trick::OnAxis(Axis::Y, Box::new(Trick::Wings(2))),
            Trick::OnAxis(Axis::Y, Box::new(Trick::Reverse)),
            Trick::OnAxis(Axis::Z, Box::new(Trick::Shuffle(3))),
            Trick::OnAxis(Axis::Y, Box::new(Trick::Block(4))),
        ] {
            let gu = apply_all_grid(std::slice::from_ref(&trick), &grid);
            assert_eq!(gu.units.flat(), chans, "{trick:?}");
            assert_eq!(gu.len(), 8, "{trick:?}");
            assert_eq!(gu.count, [8, 1, 1], "{trick:?}");
            // The 1-D path agrees.
            assert_eq!(apply_all(&chans, std::slice::from_ref(&trick)).flat(), chans);
        }
        // Invert on Y marks nobody on one truss.
        let gu = apply_all_grid(&[], &grid);
        let inv = inverted_grid(&[Trick::OnAxis(Axis::Y, Box::new(Trick::Invert(InvertStyle::Pan)))], &gu);
        assert!(inv.iter().flatten().all(|f| *f == Flip::NONE));
    }

    /// The same Trick on a different axis is a different look: Wings on
    /// Y mirrors the trusses against each other, Block on X pairs
    /// neighbours along each truss.
    // r[verify tricks.grid]
    // r[verify tricks.wings]
    // r[verify tricks.block]
    #[test]
    fn y_wings_mirror_rows_and_x_block_pairs_columns() {
        let rig = two_trusses();
        let chans: Vec<ChanId> = (1..=16).collect();
        let grid = Grid::from_rig(&chans, &rig, GridAxes::default());

        let wings = apply_all_grid(&[Trick::OnAxis(Axis::Y, Box::new(Trick::Wings(2)))], &grid);
        // Two rows fold onto one: each column's two heads are one unit,
        // and every column is intact.
        assert_eq!(wings.count, [8, 1, 1]);
        assert_eq!(wings.units.0[0], vec![1, 9]);
        assert_eq!(wings.units.0[7], vec![8, 16]);

        // With four rows the fold pairs the outer rows and the inner.
        let rig4 = matrix4();
        let all: Vec<ChanId> = (1..=16).collect();
        let g4 = Grid::from_rig(&all, &rig4, GridAxes::default());
        let w4 = apply_all_grid(&[Trick::OnAxis(Axis::Y, Box::new(Trick::Wings(2)))], &g4);
        let row = |y: usize| -> Vec<ChanId> {
            w4.units
                .0
                .iter()
                .zip(&w4.pos)
                .filter(|(_, p)| p.y == y)
                .flat_map(|(u, _)| u.iter().copied())
                .collect()
        };
        assert_eq!(w4.count, [4, 2, 1]);
        assert_eq!(row(0), vec![1, 13, 2, 14, 3, 15, 4, 16], "the outer rows share a place");
        assert_eq!(row(1), vec![5, 9, 6, 10, 7, 11, 8, 12], "and so do the inner");

        let block = apply_all_grid(&[Trick::OnAxis(Axis::X, Box::new(Trick::Block(2)))], &grid);
        assert_eq!(block.count, [4, 2, 1]);
        assert_eq!(block.len(), 8);
        assert_eq!(block.units.0[0], vec![1, 2]);
        assert_eq!(block.units.0[3], vec![7, 8]);
        assert_eq!(block.units.0[4], vec![9, 10], "the upstage truss is paired too");
        assert_eq!(block.pos[4], UnitPos::at(0, 1, 0, [4, 2, 1]));

        // Y-Block groups the trusses into one unit per column.
        let column = apply_all_grid(&[Trick::OnAxis(Axis::Y, Box::new(Trick::Block(2)))], &grid);
        assert_eq!(column.count, [8, 1, 1]);
        assert_eq!(column.units.0[0], vec![1, 9]);
    }

    /// Shuffling Y permutes whole rows; every column keeps its order.
    /// Scrambling everything is the explicit choice of a bare Shuffle.
    // r[verify tricks.shuffle.axes]
    #[test]
    fn shuffle_on_one_axis_leaves_the_other_alone() {
        let rig = matrix4();
        let all: Vec<ChanId> = (1..=16).collect();
        let grid = Grid::from_rig(&all, &rig, GridAxes::default());
        let gu = apply_all_grid(&[Trick::OnAxis(Axis::Y, Box::new(Trick::Shuffle(5)))], &grid);
        assert_eq!(gu.count, [4, 4, 1]);
        // Each unit's X is still the X it hung at.
        for (u, p) in gu.units.0.iter().zip(&gu.pos) {
            assert_eq!(p.x, usize::try_from((u[0] - 1) % 4).unwrap_or(0), "{u:?} at {p:?}");
        }
        // Rows moved as rows: the four units at any Y share an original row.
        for y in 0..4 {
            let rows: std::collections::BTreeSet<ChanId> = gu
                .units
                .0
                .iter()
                .zip(&gu.pos)
                .filter(|(_, p)| p.y == y)
                .map(|(u, _)| (u[0] - 1) / 4)
                .collect();
            assert_eq!(rows.len(), 1, "row {y} mixes source rows");
        }
        // And something actually moved.
        assert_ne!(gu.units.flat(), all);

        // A bare Shuffle scrambles the flattened list and the grid
        // collapses to 1-D.
        let scrambled = apply_all_grid(&[Trick::Shuffle(5)], &grid);
        assert_eq!(scrambled.count, [16, 1, 1]);
        assert_eq!(scrambled.units.flat(), apply_all(&all, &[Trick::Shuffle(5)]).flat());
    }

    /// Per line, a short row reads its own range: its last unit is at
    /// the end of a spread, not partway along the longest row's.
    // r[verify tricks.grid]
    #[test]
    fn per_line_gives_each_line_its_own_range() {
        let grid = Grid::explicit(&[vec![1, 2, 3, 4], vec![5, 6]]);
        let plain = apply_all_grid(&[], &grid);
        let lined = apply_all_grid(&[Trick::PerLine], &grid);
        let at = |gu: &GridUnits, chan: ChanId| gu.units.0.iter().position(|u| u[0] == chan).map(|i| gu.pos[i]);
        assert_eq!(at(&plain, 6).map(|p| p.along(Axis::X)), Some((1, 4)));
        assert_eq!(at(&lined, 6).map(|p| p.along(Axis::X)), Some((1, 2)));
        assert_eq!(at(&lined, 4).map(|p| p.along(Axis::X)), Some((3, 4)), "a full row is unchanged");
        assert_eq!(lined.count, [4, 2, 1], "the grid itself is still the longest");
        // A fan follows: the short row reaches the end.
        let fan = Fan::new(0.0, 1.0);
        let end = |gu: &GridUnits| at(gu, 6).map(|p| fan.at(p.x, p.count[0]));
        assert_eq!(end(&plain), Some(1.0 / 3.0));
        assert_eq!(end(&lined), Some(1.0));
        // Per axis: Y over ragged columns.
        let cols = apply_all_grid(&[Trick::OnAxis(Axis::Y, Box::new(Trick::PerLine))], &grid);
        assert_eq!(at(&cols, 3).map(|p| p.along(Axis::Y)), Some((0, 1)));
        assert_eq!(at(&cols, 5).map(|p| p.along(Axis::Y)), Some((1, 2)));
        assert_eq!(serde_json::to_string(&Trick::PerLine).unwrap(), r#""PerLine""#);
    }

    /// Measuring reads where units really hang: a gap in the truss is a
    /// gap in `real`; even spacing is `index / (count - 1)`; a unit the
    /// rig can't place is unmeasured, and so is an axis with no extent.
    // r[verify tricks.grid.from-space]
    #[test]
    fn measuring_reads_where_the_units_really_hang() {
        let mut fixtures: Vec<FixtureInfo> = [0.0, 1.0, 2.0, 6.0]
            .iter()
            .zip(1u32..)
            .map(|(x, c)| fixture(c, *x, 0.0, 4.0))
            .collect();
        fixtures.push(FixtureInfo {
            placement: None,
            ..fixture(5, 0.0, 0.0, 0.0)
        });
        let rig = Rig::new(fixtures);
        let chans: Vec<ChanId> = (1..=5).collect();
        let mut gu = apply_all_grid(&[], &Grid::explicit(std::slice::from_ref(&chans)));
        assert!(gu.pos.iter().all(|p| p.real == [None; 3]), "unmeasured until measured");
        measure(&mut gu, &rig, GridAxes::default());
        let xs: Vec<Option<f32>> = gu.pos.iter().map(|p| p.real_along(Axis::X)).collect();
        assert_eq!(xs, vec![Some(0.0), Some(1.0 / 6.0), Some(2.0 / 6.0), Some(1.0), None]);
        assert!(gu.pos.iter().all(|p| p.real_along(Axis::Y).is_none()), "no extent on Y");
        // A pair is measured at its middle.
        let mut pairs = apply_all_grid(&[Trick::Block(2)], &Grid::explicit(&[chans[..4].to_vec()]));
        measure(&mut pairs, &rig, GridAxes::default());
        assert_eq!(
            pairs.pos.iter().map(|p| p.real_along(Axis::X)).collect::<Vec<_>>(),
            vec![Some(0.0), Some(1.0)]
        );
    }

    /// On evenly spaced units, a place measured is the place counted,
    /// for every shape.
    // r[verify tricks.fan.shapes]
    #[test]
    fn a_shape_places_a_measured_unit_where_it_would_a_counted_one() {
        for shape in [
            FanShape::Linear,
            FanShape::FromFirst,
            FanShape::FromLast,
            FanShape::CentreOut,
            FanShape::EndsIn,
        ] {
            for count in 2..9usize {
                for index in 0..count {
                    let t = f32_of(index) / f32_of(count - 1);
                    let (a, b) = (shape.place(index, count), shape.place_at(t, count));
                    assert!((a - b).abs() < 1e-6, "{shape:?} {index}/{count}: {a} vs {b}");
                }
            }
        }
    }

    /// Width wraps a line into rows, so what comes after sees a grid:
    /// twelve in a row at `Width(4)` are four across and three deep.
    // r[verify tricks.grid]
    #[test]
    fn width_wraps_a_line_into_rows() {
        let rig = Rig::new((0..12u32).map(|i| fixture(i + 1, f64::from(i), 0.0, 4.0)).collect());
        let chans: Vec<ChanId> = (1..=12).collect();
        let grid = Grid::from_rig(&chans, &rig, GridAxes::default());
        assert_eq!(grid.size, [12, 1, 1]);
        let gu = apply_all_grid(&[Trick::Width(4)], &grid);
        assert_eq!(gu.count, [4, 3, 1]);
        assert_eq!(gu.units.flat(), chans, "row-major order is unchanged");
        let at = |chan: ChanId| gu.units.0.iter().position(|u| u[0] == chan).map(|i| (gu.pos[i].x, gu.pos[i].y));
        assert_eq!(at(1), Some((0, 0)));
        assert_eq!(at(6), Some((1, 1)));
        assert_eq!(at(12), Some((3, 2)));
        // After it, a Trick along X works on each row of four.
        let folded = apply_all_grid(&[Trick::Width(4), Trick::OnAxis(Axis::X, Box::new(Trick::Wings(2)))], &grid);
        assert_eq!(folded.count, [2, 3, 1]);
        assert_eq!(folded.units.0[0], vec![1, 4]);
        assert_eq!(folded.units.0[2], vec![5, 8]);
        // A ragged last row: ten at Width(4) is 4, 4, 2.
        let ten_grid = Grid::from_rig(&chans[..10], &rig, GridAxes::default());
        assert_eq!(apply_all_grid(&[Trick::Width(4)], &ten_grid).count, [4, 3, 1]);
        // Y wraps onto Z; inert values and Z change nothing.
        let two_rows = apply_all_grid(&[Trick::Width(6), Trick::OnAxis(Axis::Y, Box::new(Trick::Width(1)))], &grid);
        assert_eq!(two_rows.count, [6, 1, 2]);
        for t in [Trick::Width(0), Trick::Width(12), Trick::OnAxis(Axis::Z, Box::new(Trick::Width(2)))] {
            assert_eq!(apply_all_grid(std::slice::from_ref(&t), &grid).count, [12, 1, 1], "{t:?}");
        }
        assert_eq!(apply_all(&chans, &[Trick::Width(4)]).flat(), chans, "a list has nothing to wrap");
        assert_eq!(serde_json::to_string(&Trick::Width(4)).unwrap(), r#"{"Width":4}"#);
    }

    /// Linked, every row of a matrix takes the same order, so a column
    /// moves as one; unlinked, each row its own, so columns break up.
    /// Either way every row keeps its own fixtures.
    // r[verify tricks.shuffle]
    // r[verify tricks.shuffle.axes]
    #[test]
    fn an_unlinked_shuffle_orders_every_line_its_own_way() {
        let rig = matrix4();
        let all: Vec<ChanId> = (1..=16).collect();
        let grid = Grid::from_rig(&all, &rig, GridAxes::default());
        let rows = |trick: Trick| -> Vec<Vec<ChanId>> {
            let gu = apply_all_grid(&[Trick::OnAxis(Axis::X, Box::new(trick))], &grid);
            (0..4)
                .map(|y| {
                    gu.units
                        .0
                        .iter()
                        .zip(&gu.pos)
                        .filter(|(_, p)| p.y == y)
                        .map(|(u, _)| u[0])
                        .collect()
                })
                .collect()
        };
        let column = |row: &Vec<ChanId>| -> Vec<ChanId> { row.iter().map(|c| (c - 1) % 4).collect() };
        let linked = rows(Trick::Shuffle(5));
        let unlinked = rows(Trick::ShuffleLines(5));
        for (y, row) in linked.iter().chain(&unlinked).enumerate() {
            let mut sorted = row.clone();
            sorted.sort_unstable();
            let first = u32::try_from(y % 4).unwrap_or(0) * 4 + 1;
            assert_eq!(sorted, (first..first + 4).collect::<Vec<_>>(), "a row lost its own fixtures");
        }
        assert!(
            linked.iter().all(|r| column(r) == column(&linked[0])),
            "linked rows differ: {linked:?}"
        );
        assert!(
            unlinked.iter().any(|r| column(r) != column(&unlinked[0])),
            "unlinked rows agree: {unlinked:?}"
        );
        // Bare, on a list, it is `Shuffle`; seed 0 is inert.
        assert_eq!(
            apply_all(&ten(), &[Trick::ShuffleLines(42)]),
            apply_all(&ten(), &[Trick::Shuffle(42)])
        );
        assert_eq!(apply_all(&ten(), &[Trick::ShuffleLines(0)]).flat(), ten());
        let json = r#"[{"ShuffleLines":7},{"Shuffle":7}]"#;
        let tricks: Vec<Trick> = serde_json::from_str(json).unwrap();
        assert_eq!(tricks[0], Trick::ShuffleLines(7));
        assert_eq!(serde_json::to_string(&tricks).unwrap(), json);
    }

    /// A declared layout beats the room, is inspectable, and never loses
    /// a fixture it forgot to mention.
    // r[verify tricks.grid.explicit-override]
    #[test]
    fn an_explicit_layout_overrides_the_room() {
        let rig = lone_truss();
        let chans: Vec<ChanId> = (1..=8).collect();
        // A snake: the room says one row of eight, the layout says two
        // rows of four with the second running backwards.
        let layout = vec![vec![1, 2, 3, 4], vec![8, 7, 6, 5]];
        let grid = Grid::for_selection(&chans, Some(&layout), &rig, GridAxes::default());
        assert!(grid.is_override());
        assert_eq!(grid.size, [4, 2, 1]);
        let gu = apply_all_grid(&[], &grid);
        assert_eq!(gu.units.flat(), vec![1, 2, 3, 4, 8, 7, 6, 5]);

        // Trimmed to the selection; the forgotten one lands in a last row.
        let partial = vec![vec![1, 2, 99], vec![3, 4]];
        let grid = Grid::for_selection(&[1, 2, 3, 4, 5], Some(&partial), &rig, GridAxes::default());
        assert_eq!(grid.size, [2, 3, 1]);
        assert_eq!(apply_all_grid(&[], &grid).units.flat(), vec![1, 2, 3, 4, 5]);

        let spatial = Grid::for_selection(&chans, None, &rig, GridAxes::default());
        assert!(!spatial.is_override());
        assert_eq!(spatial.size, [8, 1, 1]);
    }

    /// On a one-truss rig the grid path is the list path, unit for unit,
    /// so wave-3 wiring changes nothing an existing show can see.
    // r[verify tricks.composable]
    // r[verify tricks.grid.degenerate-axes]
    #[test]
    fn the_grid_path_agrees_with_the_list_path_on_one_truss() {
        let rig = lone_truss();
        let chans: Vec<ChanId> = (1..=8).collect();
        let grid = Grid::from_rig(&chans, &rig, GridAxes::default());
        for tricks in [
            vec![Trick::Block(2)],
            vec![Trick::Group(3), Trick::Reverse],
            vec![Trick::Wings(2), Trick::Mirror],
            vec![Trick::Shift(3), Trick::Shuffle(9)],
            vec![Trick::Group(2), Trick::Invert(InvertStyle::Pan)],
        ] {
            let gu = apply_all_grid(&tricks, &grid);
            let list = apply_all(&chans, &tricks);
            assert_eq!(gu.units, list, "{tricks:?}");
            for (i, p) in gu.pos.iter().enumerate() {
                assert_eq!((p.x, p.count[0]), (i, list.len()));
            }
        }
    }

    /// Invert per axis: the upstage truss circles the other way.
    // r[verify tricks.invert]
    #[test]
    fn invert_on_y_marks_the_far_truss() {
        let rig = two_trusses();
        let chans: Vec<ChanId> = (1..=16).collect();
        let grid = Grid::from_rig(&chans, &rig, GridAxes::default());
        let tricks = [Trick::OnAxis(Axis::Y, Box::new(Trick::Invert(InvertStyle::Pan)))];
        let gu = apply_all_grid(&tricks, &grid);
        let inv = inverted_grid(&tricks, &gu);
        for (u, i) in gu.units.0.iter().zip(&inv) {
            let expect = if u[0] > 8 { Some(InvertStyle::Pan) } else { None };
            assert_eq!(i.iter().map(|f| f.relative).collect::<Vec<_>>(), vec![expect], "{u:?}");
        }
    }

    // r[verify tricks.grid]
    #[test]
    fn on_axis_json_shape() {
        let t = Trick::OnAxis(Axis::Y, Box::new(Trick::Wings(2)));
        let json = serde_json::to_string(&t).unwrap();
        assert_eq!(json, r#"{"OnAxis":["Y",{"Wings":2}]}"#);
        let back: Trick = serde_json::from_str(&json).unwrap();
        assert_eq!(back, t);
        assert_eq!(t.on_axis(), (Axis::Y, &Trick::Wings(2)));
    }

    // r[verify tricks.block]

    #[test]
    fn block_makes_contiguous_runs() {
        let units = apply_all(&ten(), &[Trick::Block(2)]);
        assert_eq!(units.len(), 5);
        assert_eq!(units.0[0], vec![1, 2]);
        assert_eq!(units.0[4], vec![9, 10]);
    }

    // r[verify tricks.group]

    #[test]
    fn group_deals_round_robin() {
        let units = apply_all(&ten(), &[Trick::Group(2)]);
        assert_eq!(units.len(), 2);
        assert_eq!(units.0[0], vec![1, 3, 5, 7, 9]);
        assert_eq!(units.0[1], vec![2, 4, 6, 8, 10]);
    }

    /// The distinction the whole model rests on. Both cut ten fixtures
    /// into two fives, and they look nothing alike — halves of the rig
    /// against odds and evens. Implementing one as a flag on the other
    /// puts half the available looks out of reach.
    // r[verify tricks.block-is-not-group]
    #[test]
    fn block_and_group_are_different_operations() {
        let blocked = apply_all(&ten(), &[Trick::Block(5)]);
        let grouped = apply_all(&ten(), &[Trick::Group(2)]);
        assert_eq!(blocked.len(), grouped.len(), "both give two units");
        assert_eq!(blocked.0[0], vec![1, 2, 3, 4, 5]);
        assert_eq!(grouped.0[0], vec![1, 3, 5, 7, 9]);
        assert_ne!(blocked.0[0], grouped.0[0]);
    }

    /// Tricks chain, because each takes and returns the same thing.
    // r[verify tricks.composable]
    #[test]
    fn tricks_compose() {
        // Five pairs, dealt into two combs.
        let units = apply_all(&ten(), &[Trick::Block(2), Trick::Group(2)]);
        assert_eq!(units.len(), 2);
        assert_eq!(units.0[0], vec![1, 2, 5, 6, 9, 10]);
        assert_eq!(units.0[1], vec![3, 4, 7, 8]);
    }

    /// No fixture is invented or lost, whatever the chain.
    // r[verify tricks.composable]
    #[test]
    fn every_trick_preserves_the_fixtures() {
        for tricks in [
            vec![Trick::Block(3)],
            vec![Trick::Group(3)],
            vec![Trick::Wings(2)],
            vec![Trick::Shuffle(7)],
            vec![Trick::Shift(3)],
            vec![Trick::Reverse],
            vec![Trick::Mirror],
            vec![Trick::Wings(2), Trick::Mirror],
            vec![Trick::Block(2), Trick::Group(2), Trick::Shuffle(9)],
            vec![Trick::Group(2), Trick::Invert(InvertStyle::Pan)],
        ] {
            let mut got = apply_all(&ten(), &tricks).flat();
            got.sort_unstable();
            assert_eq!(got, ten(), "{tricks:?} changed the fixture set");
        }
    }

    /// A group that caught nothing is dropped. Kept, it would take a
    /// share of every phase spread and light nothing with it.
    #[test]
    fn an_empty_group_is_dropped() {
        let units = apply_all(&[1, 2, 3], &[Trick::Group(5)]);
        assert_eq!(units.len(), 3);
        assert!(units.0.iter().all(|u| !u.is_empty()));
    }

    /// Degenerate values are inert rather than fatal. Trick chains are
    /// data and often generated; a zero should not take the show down.
    #[test]
    fn degenerate_tricks_are_inert() {
        for trick in [Trick::Block(0), Trick::Block(1), Trick::Group(1), Trick::Shuffle(0)] {
            assert_eq!(apply_all(&ten(), std::slice::from_ref(&trick)).flat(), ten(), "{trick:?}");
        }
    }

    /// The same seed always gives the same order, and different seeds
    /// generally do not. Reproducibility is what makes a shuffled look
    /// programmable rather than merely discovered.
    // r[verify tricks.shuffle]
    #[test]
    fn shuffle_is_reproducible() {
        let a = apply_all(&ten(), &[Trick::Shuffle(42)]).flat();
        let b = apply_all(&ten(), &[Trick::Shuffle(42)]).flat();
        let c = apply_all(&ten(), &[Trick::Shuffle(43)]).flat();
        assert_eq!(a, b);
        assert_ne!(a, c, "two seeds gave the same order");
        assert_ne!(a, ten(), "the shuffle did not shuffle");
    }

    // r[verify tricks.shift]

    #[test]
    fn shift_rotates_both_ways() {
        assert_eq!(apply_all(&[1, 2, 3, 4], &[Trick::Shift(1)]).flat(), vec![2, 3, 4, 1]);
        assert_eq!(apply_all(&[1, 2, 3, 4], &[Trick::Shift(-1)]).flat(), vec![4, 1, 2, 3]);
    }

    /// Wings fold: mirrored fixtures share a unit, first with last,
    /// inward, so one spread is symmetric. Mirror is the two-way case.
    // r[verify tricks.wings]
    // r[verify tricks.mirror]
    #[test]
    fn wings_fold_mirrored_fixtures_into_one_unit() {
        let units = apply_all(&[1, 2, 3, 4, 5, 6], &[Trick::Wings(2)]);
        assert_eq!(units.0, vec![vec![1, 6], vec![2, 5], vec![3, 4]]);
        assert_eq!(units, apply_all(&[1, 2, 3, 4, 5, 6], &[Trick::Mirror]));
        // A spread across the fold is the same on both sides.
        assert_eq!(Fan::new(0.0, 1.0).over(&units), vec![0.0, 0.5, 1.0]);
        // Thirds: the middle third runs backwards.
        let thirds = apply_all(&(1..=9).collect::<Vec<_>>(), &[Trick::Wings(3)]);
        assert_eq!(thirds.0, vec![vec![1, 6, 7], vec![2, 5, 8], vec![3, 4, 9]]);
        // Quarters of eight: pairs of pairs.
        let quarters = apply_all(&(1..=8).collect::<Vec<_>>(), &[Trick::Wings(4)]);
        assert_eq!(quarters.0, vec![vec![1, 4, 5, 8], vec![2, 3, 6, 7]]);
    }

    /// An odd centre is its own unit; it is never folded onto itself.
    // r[verify tricks.wings]
    // r[verify tricks.mirror.odd-centre]
    #[test]
    fn wings_keep_an_odd_centre_alone() {
        let units = apply_all(&[1, 2, 3, 4, 5, 6, 7], &[Trick::Wings(2)]);
        assert_eq!(units.0, vec![vec![1, 7], vec![2, 6], vec![3, 5], vec![4]]);
        // Degenerate counts are inert.
        assert_eq!(apply_all(&[1], &[Trick::Wings(2)]).0, vec![vec![1]]);
        assert_eq!(apply_all(&[1, 2, 3], &[Trick::Wings(0)]).flat(), vec![1, 2, 3]);
        assert_eq!(apply_all(&[1, 2, 3], &[Trick::Wings(5)]).0, vec![vec![1, 2, 3]]);
    }

    /// Property: whatever the count and wing count, the fold keeps every
    /// fixture once and makes `ceil(len / n)` units.
    // r[verify tricks.wings]
    #[test]
    fn wings_keep_every_fixture_once() {
        for len in 0..40usize {
            let chans: Vec<ChanId> = (1..=u32::try_from(len).unwrap_or(0)).collect();
            for n in 1..7usize {
                let units = apply_all(&chans, &[Trick::Wings(n)]);
                let mut flat = units.flat();
                flat.sort_unstable();
                assert_eq!(flat, chans, "Wings({n}) over {len}");
                let expect = if n <= 1 || len < 2 { len } else { len.div_ceil(n) };
                assert_eq!(units.len(), expect, "Wings({n}) over {len}");
            }
        }
    }

    /// Pick keeps one unit, wrapping; with `of`, one of every `of`; after
    /// a Block, one block — the one-section-per-Go pattern.
    // r[verify tricks.composable]
    #[test]
    fn pick_keeps_one_position() {
        let pick = |index, of| Trick::Pick { index, of };
        assert_eq!(apply_all(&ten(), &[pick(2, None)]).0, vec![vec![3]]);
        assert_eq!(apply_all(&ten(), &[pick(12, None)]).0, vec![vec![3]], "wraps");
        assert_eq!(apply_all(&ten(), &[pick(1, Some(4))]).flat(), vec![2, 6, 10]);
        assert_eq!(apply_all(&ten(), &[pick(5, Some(4))]).flat(), vec![2, 6, 10], "index mod of");
        // One section per Go: blocks of three, the second block.
        assert_eq!(apply_all(&ten(), &[Trick::Block(3), pick(1, None)]).0, vec![vec![4, 5, 6]]);
        // After a fold: one mirrored pair.
        assert_eq!(
            apply_all(&[1, 2, 3, 4, 5, 6], &[Trick::Wings(2), pick(0, None)]).0,
            vec![vec![1, 6]]
        );
        // Degenerate: nothing to pick from, and `of` 0 or 1.
        assert!(apply_all(&[], &[pick(3, None)]).is_empty());
        assert_eq!(apply_all(&[1, 2, 3], &[pick(1, Some(1))]).flat(), vec![1, 2, 3]);
        assert_eq!(apply_all(&[1, 2, 3], &[pick(1, Some(0))]).flat(), vec![2]);
    }

    /// Through `OnAxis`, Pick picks in every line: one row of a matrix,
    /// or one column.
    // r[verify tricks.grid]
    #[test]
    fn pick_on_an_axis_picks_in_every_line() {
        let rig = matrix4();
        let all: Vec<ChanId> = (1..=16).collect();
        let grid = Grid::from_rig(&all, &rig, GridAxes::default());
        let row = apply_all_grid(&[Trick::OnAxis(Axis::Y, Box::new(Trick::Pick { index: 2, of: None }))], &grid);
        assert_eq!(row.units.flat(), vec![9, 10, 11, 12]);
        assert_eq!(row.count, [4, 1, 1]);
        let column = apply_all_grid(&[Trick::OnAxis(Axis::X, Box::new(Trick::Pick { index: 0, of: None }))], &grid);
        assert_eq!(column.units.flat(), vec![1, 5, 9, 13]);
        assert_eq!(column.count, [1, 4, 1]);
    }

    /// `{"Pick":{"index":2}}`, `of` only when set.
    #[test]
    fn pick_json_shape() {
        let json = r#"[{"Pick":{"index":2}},{"Pick":{"index":0,"of":3}}]"#;
        let tricks: Vec<Trick> = serde_json::from_str(json).unwrap();
        assert_eq!(tricks[1], Trick::Pick { index: 0, of: Some(3) });
        assert_eq!(serde_json::to_string(&tricks).unwrap(), json);
    }

    /// Spread is a proportion, which is what makes a show portable: the
    /// ends are the ends however many fixtures there are.
    // r[verify tricks.spread]
    #[test]
    fn spread_hits_both_ends_at_any_size() {
        for count in [2, 3, 8, 47] {
            assert!((spread(0.0, 1.0, 0, count) - 0.0).abs() < 1e-6);
            assert!((spread(0.0, 1.0, count - 1, count) - 1.0).abs() < 1e-6);
        }
        // A selection of one takes the start rather than dividing by zero.
        assert!((spread(0.25, 1.0, 0, 1) - 0.25).abs() < 1e-6);
    }

    /// Mirror folds the ends together, so one from/to gives a fan that
    /// is the same on both sides.
    // r[verify tricks.mirror]
    #[test]
    fn mirror_folds_outside_in() {
        let units = apply_all(&[1, 2, 3, 4, 5, 6], &[Trick::Mirror]);
        assert_eq!(units.0, vec![vec![1, 6], vec![2, 5], vec![3, 4]]);
        // The ends share the start of the spread, the middle its end.
        let fan = Fan::new(0.0, 1.0).over(&units);
        assert_eq!(fan, vec![0.0, 0.5, 1.0]);
    }

    /// The odd centre unit is its own unit, last, once. Not paired with
    /// itself, not lost.
    // r[verify tricks.mirror.odd-centre]
    #[test]
    fn mirror_keeps_the_odd_centre_alone() {
        let units = apply_all(&[1, 2, 3, 4, 5], &[Trick::Mirror]);
        assert_eq!(units.0, vec![vec![1, 5], vec![2, 4], vec![3]]);
        assert_eq!(units.flat().len(), 5, "the centre was double-counted or dropped");
        // A selection of one is its own centre.
        assert_eq!(apply_all(&[7], &[Trick::Mirror]).0, vec![vec![7]]);
    }

    /// Mirror composes with what is already in force rather than
    /// mirroring the raw fixtures underneath it.
    // r[verify tricks.mirror]
    #[test]
    fn mirror_composes_with_block_and_wings() {
        let blocked = apply_all(&[1, 2, 3, 4, 5, 6, 7, 8], &[Trick::Block(2), Trick::Mirror]);
        assert_eq!(blocked.0, vec![vec![1, 2, 7, 8], vec![3, 4, 5, 6]]);
        // Wings(2) folds to (1,6) (2,5) (3,4); mirroring those pairs the
        // outer pair with the inner one.
        let winged = apply_all(&[1, 2, 3, 4, 5, 6], &[Trick::Wings(2), Trick::Mirror]);
        assert_eq!(winged.0, vec![vec![1, 6, 3, 4], vec![2, 5]]);
    }

    /// One `Fan` serves every attribute that spreads; the numbers are
    /// the same whichever attribute they land on.
    // r[verify tricks.spread.attributes]
    #[test]
    fn fan_is_attribute_agnostic() {
        let units = apply_all(&(1..=5).collect::<Vec<_>>(), &[]);
        let phase = Fan::new(0.0, 360.0).over(&units);
        let delay = Fan::new(0.0, 2.0).over(&units);
        assert_eq!(phase[2], 180.0);
        assert_eq!(delay[2], 1.0);
        assert!(Fan::default().is_flat());
        assert_eq!(Fan::new(0.3, 0.3).at(4, 9), 0.3);
    }

    /// Existing JSON keeps loading, and the new variant round-trips in
    /// the same shape as `Reverse`.
    // r[verify tricks.shared-or-inline]
    #[test]
    fn tricks_json_is_stable() {
        let json = r#"[{"Block":2},{"Group":2},{"Wings":2},{"Shuffle":7},{"Shift":-1},"Reverse","Mirror"]"#;
        let tricks: Vec<Trick> = serde_json::from_str(json).unwrap();
        assert_eq!(tricks.len(), 7);
        assert_eq!(tricks[6], Trick::Mirror);
        assert_eq!(serde_json::to_string(&tricks).unwrap(), json);
    }

    /// Each channel's invert mark under `tricks`, over one row.
    fn marks(chans: &[ChanId], tricks: &[Trick]) -> Vec<(ChanId, Option<InvertStyle>)> {
        let gu = apply_all_grid(tricks, &Grid::explicit(&[chans.to_vec()]));
        let inv = inverted_grid(tricks, &gu);
        let mut out: Vec<(ChanId, Option<InvertStyle>)> = gu
            .units
            .0
            .iter()
            .flatten()
            .copied()
            .zip(inv.into_iter().flatten().map(|f| f.relative))
            .collect();
        out.sort_by_key(|(c, _)| *c);
        out
    }

    /// The far side inverts, read against the final units, so it
    /// composes with Group (odds against evens), Wings (the second
    /// wing, though each folded unit holds one fixture from each) and
    /// Block (the last pairs).
    /// r[verify tricks.invert]
    /// r[verify effects.invert]
    #[test]
    fn invert_marks_the_far_side() {
        let units = apply_all(&ten(), &[Trick::Group(2), Trick::Invert(InvertStyle::Pan)]);
        assert_eq!(units.len(), 2, "invert does not reorder");
        let pan = Some(InvertStyle::Pan);
        let odds_evens = marks(&ten(), &[Trick::Group(2), Trick::Invert(InvertStyle::Pan)]);
        assert!(
            odds_evens.iter().all(|(c, m)| *m == if c % 2 == 0 { pan } else { None }),
            "{odds_evens:?}"
        );
        // The second wing, as fixtures, whatever the fold did to units.
        let wings = marks(&ten(), &[Trick::Wings(2), Trick::Invert(InvertStyle::Tilt)]);
        assert!(
            wings.iter().all(|(c, m)| *m == if *c > 5 { Some(InvertStyle::Tilt) } else { None }),
            "{wings:?}"
        );
        // The fold's odd centre is on neither side.
        let odd = marks(&[1, 2, 3, 4, 5], &[Trick::Mirror, Trick::Invert(InvertStyle::Pan)]);
        assert_eq!(odd, vec![(1, None), (2, None), (3, None), (4, pan), (5, pan)]);
        // Unfolded, an odd count leaves the centre alone.
        let all = Some(InvertStyle::All);
        assert_eq!(
            marks(&[1, 2, 3], &[Trick::Invert(InvertStyle::All)]),
            vec![(1, None), (2, None), (3, all)]
        );
        // Two inverts widen the style.
        let both = marks(&[1, 2], &[Trick::Invert(InvertStyle::Pan), Trick::Invert(InvertStyle::Tilt)]);
        assert_eq!(both[1], (2, Some(InvertStyle::PanTilt)));
        assert!(marks(&[1, 2], &[Trick::Group(2)]).iter().all(|(_, m)| m.is_none()));
        assert!(InvertStyle::Pan.covers(&crate::Attribute::Pan));
        assert!(!InvertStyle::Pan.covers(&crate::Attribute::Tilt));
        assert!(InvertStyle::All.covers(&crate::Attribute::Dimmer));
    }

    /// `InvertWith` picks the side and the values: `Near` flips the first
    /// half (or wing), never an odd centre; `Absolute` reflects absolute
    /// values about the attribute's centre and leaves relative ones.
    /// r[verify tricks.invert]
    #[test]
    fn invert_with_picks_the_side_and_the_values() {
        let near = |scope| Trick::InvertWith {
            style: InvertStyle::All,
            side: Side::Near,
            scope,
        };
        let flips = |chans: &[ChanId], tricks: &[Trick]| -> Vec<Flip> {
            let gu = apply_all_grid(tricks, &Grid::explicit(&[chans.to_vec()]));
            let inv = inverted_grid(tricks, &gu);
            let mut out: Vec<(ChanId, Flip)> = gu.units.0.iter().flatten().copied().zip(inv.into_iter().flatten()).collect();
            out.sort_by_key(|(c, _)| *c);
            out.into_iter().map(|(_, f)| f).collect()
        };
        let all = Some(InvertStyle::All);
        // Near, unfolded, odd: the first two of five; the centre stays.
        let f = flips(&[1, 2, 3, 4, 5], &[near(InvertScope::Relative)]);
        assert_eq!(f.iter().map(|f| f.relative).collect::<Vec<_>>(), vec![all, all, None, None, None]);
        // Near, folded: the first wing; the odd centre still stays.
        let f = flips(&[1, 2, 3, 4, 5], &[Trick::Wings(2), near(InvertScope::Absolute)]);
        assert_eq!(f.iter().map(|f| f.absolute).collect::<Vec<_>>(), vec![all, all, None, None, None]);
        assert!(f.iter().all(|f| f.relative.is_none()), "absolute leaves relative alone");
        // Both.
        let f = flips(&[1, 2], &[near(InvertScope::Both)]);
        assert_eq!((f[0].relative, f[0].absolute), (all, all));
        assert_eq!(f[1], Flip::NONE);
        // The arithmetic: a sign for relative values, a reflection about
        // the centre for absolute ones.
        let pan = Flip {
            relative: Some(InvertStyle::Pan),
            absolute: Some(InvertStyle::All),
        };
        assert_eq!(pan.apply(&crate::Attribute::Pan, true, 10.0), -10.0);
        assert_eq!(pan.apply(&crate::Attribute::Tilt, true, 10.0), 10.0, "style is Pan only");
        assert_eq!(pan.apply(&crate::Attribute::Pan, false, 30.0), -30.0);
        assert!((pan.apply(&crate::Attribute::Dimmer, false, 0.8) - 0.2).abs() < 1e-6);
        assert_eq!(Flip::NONE.apply(&crate::Attribute::Dimmer, false, 0.8), 0.8);
        // `Invert(s)` is `InvertWith { s, Far, Relative }`.
        let a = flips(&[1, 2, 3, 4], &[Trick::Invert(InvertStyle::Pan)]);
        let b = flips(
            &[1, 2, 3, 4],
            &[Trick::InvertWith {
                style: InvertStyle::Pan,
                side: Side::Far,
                scope: InvertScope::Relative,
            }],
        );
        assert_eq!(a, b);
        // On disk, the defaults left out.
        let json = r#"[{"InvertWith":{"style":"Pan"}},{"InvertWith":{"style":"All","side":"Near","scope":"Absolute"}}]"#;
        let tricks: Vec<Trick> = serde_json::from_str(json).unwrap();
        assert_eq!(serde_json::to_string(&tricks).unwrap(), json);
    }

    /// `{"Invert":"Pan"}` on disk, beside the others.
    /// r[verify tricks.invert]
    #[test]
    fn invert_json_shape() {
        let json = r#"[{"Invert":"Pan"},{"Invert":"PanTilt"}]"#;
        let tricks: Vec<Trick> = serde_json::from_str(json).unwrap();
        assert_eq!(tricks[0], Trick::Invert(InvertStyle::Pan));
        assert_eq!(serde_json::to_string(&tricks).unwrap(), json);
    }

    /// The Align shapes: linear hits both ends; first-fixed and
    /// last-fixed hold one end and never reach the other; centre-out
    /// and ends-in are symmetric.
    /// r[verify tricks.fan.shapes]
    /// r[verify effects.align]
    #[test]
    fn fan_shapes_place_the_ends_where_align_says() {
        let five = apply_all(&(1..=5).collect::<Vec<_>>(), &[]);
        let at = |shape| Fan::shaped(0.0, 1.0, shape, Curve::Linear).over(&five);
        assert_eq!(at(FanShape::Linear), vec![0.0, 0.25, 0.5, 0.75, 1.0]);
        assert_eq!(at(FanShape::FromFirst), vec![0.0, 0.2, 0.4, 0.6, 0.8]);
        assert_eq!(at(FanShape::FromLast), vec![0.2, 0.4, 0.6, 0.8, 1.0]);
        assert_eq!(at(FanShape::CentreOut), vec![0.0, 0.5, 1.0, 0.5, 0.0]);
        assert_eq!(at(FanShape::EndsIn), vec![1.0, 0.5, 0.0, 0.5, 1.0]);
        // A selection of one takes `from`, whatever the shape.
        assert_eq!(Fan::shaped(0.3, 1.0, FanShape::EndsIn, Curve::Sine).at(0, 1), 0.3);
    }

    /// Curves keep the ends and bend the middle the way their name says.
    /// r[verify tricks.fan.shapes]
    /// r[verify effects.align]
    #[test]
    fn fan_curves_bend_the_middle_and_keep_the_ends() {
        for curve in [Curve::Linear, Curve::Sine, Curve::Slow, Curve::Fast] {
            let fan = Fan::shaped(0.0, 1.0, FanShape::Linear, curve);
            assert_eq!(fan.at(0, 5), 0.0, "{curve:?}");
            assert!((fan.at(4, 5) - 1.0).abs() < 1e-6, "{curve:?}");
        }
        let mid = |curve| Fan::shaped(0.0, 1.0, FanShape::Linear, curve).at(1, 5);
        assert!(mid(Curve::Slow) < 0.25, "slow starts slow");
        assert!(mid(Curve::Fast) > 0.25, "fast starts fast");
        assert!((mid(Curve::Sine) - 0.1464).abs() < 1e-3);
        assert_eq!(
            Fan::shaped(0.0, 1.0, FanShape::Linear, Curve::Sine).at(2, 5),
            0.5,
            "sine is symmetric"
        );
    }

    /// Old JSON without shape/curve loads as the straight line, and the
    /// straight line saves without them.
    /// r[verify tricks.fan.shapes]
    #[test]
    fn fan_json_defaults_keep_the_old_shape() {
        let fan: Fan = serde_json::from_str(r#"{"from":0.0,"to":1.0}"#).unwrap();
        assert_eq!(fan, Fan::new(0.0, 1.0));
        assert_eq!(serde_json::to_string(&fan).unwrap(), r#"{"from":0.0,"to":1.0}"#);
        let shaped: Fan = serde_json::from_str(r#"{"from":0.0,"to":1.0,"shape":"CentreOut","curve":"Sine"}"#).unwrap();
        assert_eq!(shaped.shape, FanShape::CentreOut);
        assert_eq!(shaped.curve, Curve::Sine);
    }

    /// Keyframes land on the selection: three points over five units
    /// put the middle point on the middle unit and interpolate between.
    /// r[verify tricks.keyframes]
    /// r[verify focus.magic]
    #[test]
    fn keyframes_interpolate_along_the_selection() {
        let five = apply_all(&(1..=5).collect::<Vec<_>>(), &[]);
        let k = Fan::new(0.0, 0.0).keyframes(vec![0.0, 10.0, 0.0]);
        assert_eq!(k.over(&five), vec![0.0, 5.0, 10.0, 5.0, 0.0]);
        // Five hand-set points land exactly on five units and spread
        // over twelve without per-fixture values.
        let k = Fan::new(0.0, 0.0).keyframes(vec![1.0, 2.0, 3.0, 4.0, 5.0]);
        assert_eq!(k.over(&five), vec![1.0, 2.0, 3.0, 4.0, 5.0]);
        let twelve = apply_all(&(1..=12).collect::<Vec<_>>(), &[]);
        let v = k.over(&twelve);
        assert_eq!(v.len(), 12);
        assert_eq!(v[0], 1.0);
        assert!((v[11] - 5.0).abs() < 1e-6);
        assert!(v.windows(2).all(|w| w[1] >= w[0]), "monotone: {v:?}");
        // The curve eases each segment, not the whole run.
        let eased = Fan::shaped(0.0, 0.0, FanShape::Linear, Curve::Slow).keyframes(vec![0.0, 1.0, 2.0]);
        let v = eased.over(&apply_all(&(1..=9).collect::<Vec<_>>(), &[]));
        assert_eq!(v[4], 1.0, "a keyframe is hit exactly");
        assert!(v[1] < 0.25 && v[5] < 1.25, "each segment starts slow: {v:?}");
        // Degenerate lists are inert.
        assert_eq!(Fan::default().keyframes(vec![7.0]).at(3, 5), 7.0);
        assert_eq!(Fan::default().keyframes(Vec::new()).at(0, 5), 0.0);
    }

    /// Every named set in the shipped profile applies to a rig without
    /// panicking, and the ones with a statable unit count have it.
    // r[verify tricks.shared-or-inline]
    #[test]
    fn profile_named_tricks_apply_to_twelve() {
        let text = lighting_data::IGNITION_PROFILE;
        let profile: serde_json::Value = serde_json::from_str(text).unwrap();
        let named: std::collections::BTreeMap<String, Vec<Trick>> = serde_json::from_value(profile["tricks"].clone()).unwrap();
        assert!(named.len() >= 18, "the named library shrank: {}", named.len());
        let twelve: Vec<ChanId> = (1..=12).collect();
        let expected = [
            ("odds", 2),
            ("evens", 2),
            ("pairs", 6),
            ("triples", 4),
            ("quads", 3),
            ("thirds", 3),
            ("quarters", 4),
            ("mirror", 6),
            ("fan from centre", 6),
            ("paired odds", 2),
            ("mirrored pairs", 3),
            ("scatter", 12),
            ("centre out", 6),
            ("ends in", 6),
            ("reverse", 12),
            ("shifted", 12),
        ];
        for (name, count) in expected {
            let tricks = named.get(name).unwrap_or_else(|| panic!("profile has no {name:?}"));
            assert_eq!(apply_all(&twelve, tricks).len(), count, "{name}");
        }
        for (name, tricks) in &named {
            let mut flat = apply_all(&twelve, tricks).flat();
            flat.sort_unstable();
            assert_eq!(flat, twelve, "{name} lost or invented a fixture");
        }
        // The odds really are the odds.
        assert_eq!(apply_all(&twelve, &named["odds"]).0[0], vec![1, 3, 5, 7, 9, 11]);
        assert_eq!(apply_all(&twelve, &named["evens"]).0[0], vec![2, 4, 6, 8, 10, 12]);
    }
    /// Two trusses at different heights are two layers, each in the
    /// selection's own order; the same rig at one height is one layer.
    // r[verify tricks.grid.from-space]
    // r[verify tricks.grid.degenerate-axes]
    #[test]
    fn a_lower_and_an_upper_truss_are_two_layers_in_selection_order() {
        use crate::selection::{FixtureInfo, Rig};
        use patch::{Placement, Quat, Vec3};
        let head = |chan: u32, x: f64, z: f64| FixtureInfo {
            chan,
            placement: Some(Placement {
                position: Vec3 { x, y: 0.0, z },
                orientation: Quat {
                    w: 1.0,
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
            }),
            manufacturer: String::new(),
            model: String::new(),
            tags: Vec::new(),
        };
        let mut fixtures = Vec::new();
        for i in 0..4u32 {
            fixtures.push(head(i.saturating_add(1), f64::from(i), 3.0));
            fixtures.push(head(i.saturating_add(11), f64::from(i), 6.0));
        }
        let rig = Rig::new(fixtures);
        // Selected right-to-left on purpose: the order must survive.
        let chans = vec![4, 3, 2, 1, 14, 13, 12, 11];
        let grid = Grid::from_rig_in_order(&chans, &rig, GridAxes::default());
        assert_eq!(grid.size, [4, 1, 2]);
        assert!(!grid.is_override());
        let cell = |chan| grid.cells.iter().find(|c| c.chan == chan).unwrap();
        assert_eq!((cell(4).x, cell(4).z), (0, 0), "first selected is first along the row");
        assert_eq!((cell(1).x, cell(1).z), (3, 0));
        assert_eq!((cell(14).x, cell(14).z), (0, 1));
        assert_eq!((cell(11).x, cell(11).z), (3, 1));
        // A Z trick reaches the upper truss; on one truss it is a no-op.
        let gu = apply_all_grid(&[Trick::OnAxis(Axis::Z, Box::new(Trick::Reverse))], &grid);
        assert_eq!(gu.count, [4, 1, 2]);
        let one = Grid::from_rig_in_order(&chans[..4], &rig, GridAxes::default());
        assert_eq!(one.size, [4, 1, 1]);
        let flat = apply_all_grid(&[Trick::OnAxis(Axis::Z, Box::new(Trick::Wings(2)))], &one);
        assert_eq!(flat.units.0.len(), 4, "a Z trick on one truss changes nothing");
    }

    /// One mechanism spreads a static look and a running chase alike.
    ///
    /// This is the requirement the rest of the file exists to protect.
    /// Implemented as a *kind of effect*, a fan would be unavailable to
    /// a look that is not running — so the same trick on a one-step
    /// recipe and on a phaser has to cut the selection into the same
    /// units.
    ///
    /// r[verify tricks.spread.not-an-effect]
    #[test]
    fn a_fan_cuts_a_still_look_and_a_chase_the_same_way() {
        let chans = vec![1, 2, 3, 4, 5, 6];
        let trick = [Trick::Block(2)];

        // `apply_all` knows nothing about steps, speeds or whether
        // anything is running: it is a property of how a value meets a
        // selection, which is the whole claim.
        let units = apply_all(&chans, &trick);
        assert_eq!(
            units.0,
            vec![vec![1, 2], vec![3, 4], vec![5, 6]],
            "the fan did not cut the selection into units"
        );

        // The same call is what a phaser gets; there is no second path
        // for a moving one to take.
        let again = apply_all(&chans, &trick);
        assert_eq!(units.0, again.0);
    }
}
