//! Effects that play per frame (a library file's `frame` function or
//! `phaser`): no recipe the cue engine walks, but a function of the clock
//! run for every fixture every frame. The cook names no runtime for them:
//! the stage carries one ([`Stage::per_frame`](crate::Stage::per_frame)),
//! laid in where the stage is made (the effect library's), and
//! [`ItemLights`](crate::live_items::ItemLights) asks it, per playing clip
//! that names one of its effects, for that frame's values.
//!
//! A frame of one runs on the lighting tick, within the runtime's own time
//! budget. A phaser allocates nothing once warm; a Luau `frame` function
//! about what its script makes, one table a fixture (effect-library-folder
//! tests/frame_allocations.rs).

use std::collections::BTreeMap;

use fixture::{Attribute, ChanId};

/// The per-frame effects a stage can play.
pub trait PerFrameEffects: Send + Sync + std::fmt::Debug {
    /// `effect` plays per frame here.
    fn plays(&self, effect: &str) -> bool;
    /// A player of its own for one build of the lights, made on the
    /// control side.
    fn player(&self) -> Box<dyn PerFramePlayer>;
}

/// Plays per-frame effects, frame by frame.
pub trait PerFramePlayer: Send {
    /// `clip`'s values at `at`, written to `out` (emptied first). A frame
    /// that fails or runs over its budget gives the effect's last good one.
    fn frame(&mut self, clip: &PerFrameClip, at: PerFrameAt, out: &mut Vec<PerFrameValue>);
}

/// One clip playing a per-frame effect, made once when the lights are built.
#[derive(Debug, Clone, PartialEq)]
pub struct PerFrameClip {
    pub effect: String,
    /// The MAtricks preset the clip names, if it names one.
    pub matricks: Option<String>,
    /// The MAtricks set on the clip itself, over the preset (or the
    /// effect's own), if it sets any.
    pub tricks: Option<PerFrameTricks>,
    pub params: BTreeMap<String, f32>,
    /// Who it lights, in selection order.
    pub fixtures: Vec<PerFrameFixture>,
}

/// MAtricks set on a clip (its tricks and its phase along X), each over
/// what the preset or the effect has; `None` leaves that one as it is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PerFrameTricks {
    pub block: Option<usize>,
    pub group: Option<usize>,
    pub wings: Option<usize>,
    /// Rows of this many (a clip's `Width`).
    pub interleave: Option<usize>,
    pub shuffle: Option<u32>,
    /// Phase across the units, degrees: the first at `.0`, the last at `.1`.
    pub phase: Option<(f32, f32)>,
}

/// One fixture a per-frame clip lights.
#[derive(Debug, Clone, PartialEq)]
pub struct PerFrameFixture {
    pub chan: ChanId,
    /// Where it hangs, metres.
    pub place: [f32; 3],
    pub groups: Vec<String>,
    pub can: Vec<Attribute>,
}

/// Where a per-frame clip is, this frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PerFrameAt {
    /// Since the clip started.
    pub secs: f32,
    pub beats: f32,
    pub bar_phase: f32,
    pub tempo: f32,
}

/// One attribute a per-frame effect set.
#[derive(Debug, Clone, PartialEq)]
pub struct PerFrameValue {
    pub chan: ChanId,
    pub attr: Attribute,
    pub value: f32,
    /// Added to what is under it, rather than set.
    pub relative: bool,
}

/// A build's player and its scratch: a copy of the lights gets a player of
/// its own.
pub(crate) struct Playing {
    effects: std::sync::Arc<dyn PerFrameEffects>,
    pub(crate) player: Box<dyn PerFramePlayer>,
    pub(crate) values: Vec<PerFrameValue>,
}

impl Playing {
    pub(crate) fn new(effects: std::sync::Arc<dyn PerFrameEffects>) -> Playing {
        let player = effects.player();
        Playing {
            effects,
            player,
            values: Vec::with_capacity(256),
        }
    }
}

impl Clone for Playing {
    fn clone(&self) -> Playing {
        Playing::new(self.effects.clone())
    }
}
