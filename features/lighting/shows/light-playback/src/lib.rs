//! The priority stack, and the macros that drive it.
//!
//! The top of the domain: what the rig is actually outputting right now,
//! given everything that wants a say. Hand, masters, flashes, faders,
//! triggers, the cue player — [`playbacks`] is the order they merge in
//! and the rule that transient beats sustained, and it is the last word
//! before a value reaches the encoder. See `docs/spec/playback.md`.
//!
//! [`macros`] is the desk's own automation: the named sequences a page
//! fader or a key fires, written against the effect library and the
//! stack below.
//!
//! Nothing depends on this crate except an application. That is what
//! being the top of a layering means, and it is why the split is worth
//! having — the merge order can be reasoned about, and tested, without
//! the cue engine or the effect library in the way.

pub mod macros;
pub mod playbacks;

pub use macros::{HostRequest, MacroRunner};
pub use playbacks::{Class, Playback, Playbacks};

#[allow(unused_imports)]
use light_effects::*;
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
