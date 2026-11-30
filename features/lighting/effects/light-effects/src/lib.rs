//! The shipped effect library: a recipe with two or more steps.
//!
//! Above [`light_show`], because an effect is written in the show's
//! own vocabulary — it is a `Recipe` whose `Timing` carries more than
//! one `Step` — and below the playback stack, which is what decides
//! whether one is running. See `docs/spec/effects.md`.
//!
//! Its own layer rather than part of `ignition-show` because the
//! dependency genuinely runs one way: an effect knows what a recipe is,
//! and nothing in `recipe` or `cue` knows this library exists. That is
//! the seam the cycle analysis found, and it is a real one — the
//! library can grow, be reordered, or be replaced without the cue engine
//! noticing.

pub mod effects;

// The layers below, imported under the names this crate has always used
// (`crate::Cue`, `crate::selection::…`, `crate::music::…`). Today's Studio
// reached them through each layer's re-exports; the layout forbids those
// facades, so each layer is named here instead.
#[allow(unused_imports)]
use light_colour::{ColorPreset, ColorSplit, Distribute, FocusPointPreset, Palettes, Ref, SplitProblem, color, preset};
#[allow(unused_imports)]
use light_patch::{
    Axis, Cmp, Dir, FixtureInfo, Group, Order, Rig, Selection, Trick, Units, Where, focus, group, pan_tilt_deg_along,
    pan_tilt_deg_to_point, selection, tricks,
};
#[allow(unused_imports)]
use light_show::*;
#[allow(unused_imports)]
use fixture::{Attribute, ChanId, ColorChannel};
#[allow(unused_imports)]
use patch::{PatchEntry, Placement, Quat, Vec3};
#[allow(unused_imports)]
use song_map as music;
#[allow(unused_imports)]
use song_map::{Bars, Position, Section, SongMap, TempoMap, TempoPoint, TimeSignature};
