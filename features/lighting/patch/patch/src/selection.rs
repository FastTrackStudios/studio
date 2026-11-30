//! Selections: *who* a recipe applies to, an expression and never a frozen
//! list. Moved here from `light-patch` (`selection.rs`), as they were;
//! resolving one against the rig (`resolve`, `holds`) stays there.

use alloc::{boxed::Box, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{ChanId, Vec3};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    #[must_use]
    pub const fn of(self, v: Vec3) -> f64 {
        match self {
            Self::X => v.x,
            Self::Y => v.y,
            Self::Z => v.z,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Cmp {
    Lt,
    Le,
    Gt,
    Ge,
}

impl Cmp {
    /// Whether `a` compares to `b` this way.
    #[must_use]
    pub fn test(self, a: f64, b: f64) -> bool {
        match self {
            Self::Lt => a < b,
            Self::Le => a <= b,
            Self::Gt => a > b,
            Self::Ge => a >= b,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Dir {
    Asc,
    Desc,
}

/// A predicate on real position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
// r[impl files.capability-over-name]
// r[impl groups.derived]
pub enum Where {
    /// One side of an axis-aligned plane. "Stage-left half" is
    /// `Half { axis: X, cmp: Gt, at: 0.0 }`.
    Half { axis: Axis, cmp: Cmp, at: f64 },
    /// Inside an axis-aligned box — a zone of the room.
    Within { min: Vec3, max: Vec3 },
    /// Within `radius` metres of a point.
    Near { at: Vec3, radius: f64 },
    /// Fixtures whose **beam lands** inside an axis-aligned box.
    ///
    /// Not where the fixture hangs — where its light arrives. The two
    /// are different questions and confusing them produces a look that
    /// is precisely wrong: selecting the wash fixtures positioned over
    /// the left of the stage and turning everything else off lit the
    /// *centre*, because those fixtures are aimed at the centre like
    /// almost every front wash in every room.
    ///
    /// `Half`/`Within` ask about position and remain right for questions
    /// about the rig — "the fixtures on the left-hand truss". This is
    /// the question to ask about the *stage*: "whatever is lighting
    /// downstage left".
    ///
    /// The beam is projected along the fixture's mount orientation to
    /// `height`, which is where the answer is wanted — faces, not the
    /// floor. A fixture pointing away from that plane is not covering
    /// anything and is excluded.
    // r[impl profile.areas.not-a-focus-point] - fixtures that cover a region, distinct from an aim
    Covers { min: Vec3, max: Vec3, height: f64 },
}

/// How to order a selection. The half that makes an effect spatial
/// rather than an accident of patch order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
// r[impl groups.order-is-data]
// r[impl groups.one-ordering-authority]
// r[impl profile.spatial-grid-is-derived]
// r[impl patch.derived-groups] - patching a fixture into the room is what
//   puts it in the right place in every selection; there is no second
//   structure to maintain that can disagree with the patch
pub enum Order {
    /// Sorted along an axis. `Axis(X, Asc)` is a left-to-right chase;
    /// `Axis(Y, Desc)` sweeps downstage to upstage.
    // r[impl profile.spatial-grid-is-derived]
    // r[impl tricks.grid.from-space] - one axis at a time from real positions
    Axis(Axis, Dir),
    /// Sorted by distance from a point — a centre-out bloom, or a ripple
    /// away from wherever the singer is standing.
    Distance {
        from: Vec3,
        dir: Dir,
    },
    Reverse,
}

/// Who a recipe applies to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
// r[impl recipes.template]
// r[impl groups.derived]
pub enum Selection {
    /// Looked up by name against the venue's real groups. An unknown
    /// name resolves to no fixtures rather than erroring — see
    /// `recipe::unresolved` for how a typo is surfaced without making
    /// the show fail.
    Group(String),
    /// A **role** from the profile, resolved through the venue's binding
    /// — `Key`, `Wash`, `Back`.
    ///
    /// The variant that makes a show portable, and the reason recipes
    /// matter. `Group("Center Washers")` names a thing that exists at
    /// exactly one address; `Role("Key")` names a job every venue fills,
    /// and the venue says which of its fixtures fills it. A cue written
    /// against roles plays in Norco, Riverside and Vegas without being
    /// touched.
    ///
    /// An unbound role resolves to no fixtures, like an unknown group —
    /// but unlike an unknown group it is a *reportable* gap, because the
    /// profile said it should be there. See `profile::Profile::gaps`.
    // r[impl profile.resolution-by-role]
    Role(String),
    /// An explicit, inline channel list — for a one-off that does not
    /// warrant naming a reusable group.
    Chans(Vec<ChanId>),
    /// Every fixture carrying this tag, case-insensitively. The venue's
    /// fixtures are already tagged, so this is free data.
    // r[impl files.capability-over-name]
    Tag(String),
    /// Every fixture whose manufacturer/model contains this text,
    /// case-insensitively — `"Betopper"`, `"Beam Moving Head"`. Fuzzy
    /// because model strings are vendor prose, unlike group names, which
    /// are operator-authored and exact by convention.
    // r[impl files.capability-over-name]
    Model(String),
    Union(Vec<Self>),
    Intersect(Vec<Self>),
    Except {
        of: Box<Self>,
        minus: Box<Self>,
    },
    /// Keep only the fixtures whose real position passes `filter`. A
    /// fixture with no known placement is dropped, not kept — a spatial
    /// question cannot be answered about it either way, and silently
    /// including it would put an unplaced fixture in a zone it may not
    /// be in.
    Where {
        of: Box<Self>,
        filter: Where,
    },
    Order {
        of: Box<Self>,
        by: Order,
    },
    /// An explicit grid layout carried through resolution — for a rig
    /// whose logical arrangement is not its physical one: a matrix hung
    /// in a spiral, a strip that snakes.
    ///
    /// `rows` is the layout, outer index Y and inner index X, each entry
    /// a channel. It **overrides** the spatial grid `tricks::Grid`
    /// derives from the rig, and the override is inspectable through
    /// [`layout_of`]. It does not widen the selection: resolution yields
    /// the rows flattened in order, keeping only channels that `of`
    /// resolves to, so a layout naming a fixture the selection does not
    /// include cannot smuggle it in. Channels `of` resolves to that the
    /// layout omits are appended after the laid-out ones, so a partial
    /// layout still lights everything — they land in the grid's last row.
    ///
    /// On disk: `{"Layout":{"of":{"Role":"Wall"},"rows":[[1,2,3],[4,5,6]]}}`.
    // r[impl tricks.grid.explicit-override]
    Layout {
        of: Box<Self>,
        rows: Vec<Vec<ChanId>>,
    },
}
