//! The lighting kind of item: a piece of a show on a track, built visibly
//! from pieces on a timeline of its own, as a Daslight / myDMX 5 **Super
//! Scene** is (`daslight/src/timeline.rs`, and the 186 KB sample show).
//!
//! - [`LightingItem`]: the item's inner timeline: [`Lane`]s top to bottom
//!   and [`Clip`]s on them. A lane is Daslight's `TIMELINE` (locked,
//!   muted), and may also name a [`Target`] (a group, a role, some
//!   fixtures): then every clip on it plays on those fixtures. A clip is a
//!   `BLOCK`: start and length, fade in and out, speed, an offset into its
//!   content (`POSITION`), loop (`ALLOWLOOP`), and what it plays
//!   ([`ClipContent`]): a cue from the show, a look (a Daslight scene), a
//!   catalogue effect with its parameters, a colour/position/beam preset,
//!   or another lighting item (a Super Scene inside a Super Scene). On top
//!   of Daslight: an intensity, a blend, and a priority (Daslight's scene
//!   `LTPPRIORITY`, moved onto the clip).
//! - **Time is musical**: clip times are beats (quarter notes) from the
//!   start of the item's content, turned into seconds through the
//!   project's tempo map (`tempo-map`), so a tempo edit moves every clip
//!   with the music. (Daslight keeps milliseconds against one grid BPM.)
//! - [`LightingItem::contributions`]: given the item and a time, what each
//!   clip contributes (its content, target, where in its content it is,
//!   its level, blend and priority), in stacking order. The view draws
//!   that list; the player evaluates the same walk every DMX frame through
//!   [`LightingItem::visit`], which borrows instead of building the list
//!   (allocating nothing), so the two agree.
//! - [`LightingItemAction`]: everything composing does; each comes down to
//!   [`item::ItemAction::SetItemData`] (and [`item::ItemAction::AddItem`]
//!   for grouping), as the audio kind's do, so the project document stores
//!   lighting items like any other and two people editing two clips both
//!   keep their change.
//! - [`convert`]: a cue list to a timeline item and back.
//!
//! **Its player** is `lighting-item-player`, registered in the engine's
//! `item::ItemKinds`: a processor per lighting track, DMX to the lighting
//! outlet, each frame evaluated live on the lighting tick
//! (`show_cook::live_items`).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod convert;
mod data;
mod envelope;
mod play;
mod resolve;

use alloc::{collections::BTreeMap, string::String, vec::Vec};

use item::{Item, ItemAction, ItemId, Items};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use show::{CueId, CueListId};

pub use envelope::ClipParam;
pub use play::{Contribution, ContributionRef, Nested, Take};
pub use resolve::{Around, ListStep, Pin, copied, goes_with, resolved};

/// What the lighting kind's items say they are.
pub const KIND: &str = "lighting";
/// The slowest and fastest a clip's content plays.
pub const MIN_SPEED: f64 = 1.0 / 16.0;
pub const MAX_SPEED: f64 = 16.0;
/// How deep lighting items may nest inside each other.
pub const MAX_NESTING: usize = 8;
/// The priority a clip plays at unless told otherwise (Daslight's normal).
pub const NORMAL_PRIORITY: u8 = 2;

/// A lane's id within its item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub struct LaneId(pub u32);

/// A clip's id within its item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub struct ClipId(pub u32);

// Who a lane, a clip or an effect plays on: the palette contract's (#868).
use palette::Target;
use playback::ColumnId;

/// Refused when a name is blank or can't be written in an item's text
/// (inside a union or a half, a name may not hold `(`, `)`, `|` or
/// `;`), or a half's plane isn't a finite number.
pub(crate) fn check_target(target: &Target, nested: bool) -> Result<(), LightingItemError> {
    let named = |name: &str| {
        if name.trim().is_empty() || (nested && name.contains(['(', ')', '|', ';'])) {
            Err(LightingItemError::NoName)
        } else {
            Ok(())
        }
    };
    match target {
        Target::Group(name) | Target::Role(name) | Target::Tag(name) => named(name),
        Target::Fixtures(_) => Ok(()),
        Target::Union(all) if all.is_empty() => Err(LightingItemError::NoName),
        Target::Union(all) => all.iter().try_for_each(|t| check_target(t, true)),
        Target::Half { at, .. } if !at.is_finite() => Err(LightingItemError::BadParameter),
        Target::Half { of, .. } => check_target(of, true),
    }
}

/// One way of cutting an effect's fixtures into units, or of reordering
/// them: grandMA3's MAtricks. The same variants and the same JSON as the
/// cue engine's `light_patch::tricks::Trick` (`{"Block":2}`, `"Mirror"`,
/// `{"OnAxis":["Y",{"Wings":2}]}`), which a contract can't name; the
/// evaluator (`show-cook`) converts one to the other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Trick {
    /// Runs of `n` neighbours, each one unit.
    Block(usize),
    /// Dealt round-robin into `n` parts (odds and evens at 2).
    Group(usize),
    /// `n` parts, every other one reversed, so the rig opens from centre.
    Wings(usize),
    /// A fixed pseudo-random order: the same seed, the same order.
    Shuffle(u32),
    /// A shuffle giving every line its own order (unlinked): through
    /// `OnAxis(X, …)` each row is shuffled separately.
    ShuffleLines(u32),
    /// Rotated by `n` units.
    Shift(isize),
    Reverse,
    /// Folded about the centre: the outermost pair one unit, and inward.
    Mirror,
    /// The sign of relative values flipped on the second half of the units.
    Invert(Invert),
    /// An invert with its side (near or far half) and its values
    /// (relative ones negated, absolute ones reflected about the
    /// attribute's centre, or both) spelled out.
    InvertWith {
        style: Invert,
        #[serde(default, skip_serializing_if = "Side::is_far")]
        side: Side,
        #[serde(default, skip_serializing_if = "InvertScope::is_relative")]
        scope: InvertScope,
    },
    /// An axis wrapped onto the next every `n` units (grandMA3's width):
    /// a line of twelve at 4 is three rows of four.
    Width(usize),
    /// Every line read on its own range (grandMA3's range per line).
    PerLine,
    /// The inner trick along one axis of the fixtures' grid.
    OnAxis(patch::Axis, alloc::boxed::Box<Trick>),
    /// One unit kept, the rest dropped (grandMA3's single-position
    /// select; "one section per Go"): unit `index` (wrapping), or with
    /// `of`, every unit at `index` mod `of`.
    Pick {
        index: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        of: Option<usize>,
    },
}

/// Which relative values [`Trick::Invert`] flips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Invert {
    Pan,
    Tilt,
    PanTilt,
    All,
}

/// Which half an [`Trick::InvertWith`] flips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub enum Side {
    Near,
    #[default]
    Far,
}

impl Side {
    #[expect(clippy::trivially_copy_pass_by_ref, reason = "serde's skip_serializing_if requires fn(&T) -> bool")]
    fn is_far(&self) -> bool {
        *self == Self::Far
    }
}

/// Which values an [`Trick::InvertWith`] flips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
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

/// Which way an effect plays across its units (the cue engine's `Play`,
/// the same JSON).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Direction {
    Forward,
    /// The other end of the selection leads.
    #[serde(alias = "Backward")]
    Reverse,
    /// Out and back: 1, 2, 3, 2, 1.
    Bounce,
    /// Each unit arrives and stays until the cycle wraps.
    Build,
    /// Inverted: the travelling point is the one that drops out.
    Negative,
}

/// A value spread across units, first to last.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FromTo {
    pub from: f64,
    pub to: f64,
}

impl FromTo {
    fn finite(self) -> bool {
        self.from.is_finite() && self.to.is_finite()
    }
}

/// What a clip says over an effect's own timing (grandMA3's MAtricks
/// phase, speed and direction layers). Unset is the effect's own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TimingOverride {
    /// Phase across the units along the grid's X, Y and Z, in degrees:
    /// the first unit at `from`, the last at `to`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase_x: Option<FromTo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase_y: Option<FromTo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase_z: Option<FromTo>,
    /// The rate, in BPM: the first unit at `from`, the last at `to`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<FromTo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<Direction>,
}

impl TimingOverride {
    /// Says nothing: the effect plays on its own timing.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == TimingOverride::default()
    }

    /// Refused when a phase isn't a finite number of degrees, or a speed
    /// isn't a finite BPM of 0 or more.
    fn check(&self) -> Result<(), LightingItemError> {
        let phases = [self.phase_x, self.phase_y, self.phase_z];
        let speed_ok = self.speed.is_none_or(|s| s.finite() && s.from >= 0.0 && s.to >= 0.0);
        if phases.iter().flatten().all(|p| p.finite()) && speed_ok {
            Ok(())
        } else {
            Err(LightingItemError::BadTiming)
        }
    }
}

/// The MAtricks of one effect: tricks that replace its own, a named trick
/// preset of the show's library, and timing over its own.
fn check_matricks(trick_preset: Option<&String>, timing: &TimingOverride) -> Result<(), LightingItemError> {
    if trick_preset.is_some_and(|name| name.trim().is_empty()) {
        return Err(LightingItemError::NoName);
    }
    timing.check()
}

/// A clip's fade and delay spread across the fixtures it plays on, in
/// beats, first unit to last, over units of its own cut by `tricks`
/// (whatever order the effect plays in): a mirrored pair or a block
/// shares one delay. The fixtures' fade is their class fade where `fade`
/// is `0 → 0`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ClipFan {
    #[serde(default)]
    pub fade: FromTo,
    #[serde(default)]
    pub delay: FromTo,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tricks: Vec<Trick>,
}

impl ClipFan {
    fn check(&self) -> Result<(), LightingItemError> {
        let ok = |v: FromTo| v.finite() && v.from >= 0.0 && v.to >= 0.0;
        if ok(self.fade) && ok(self.delay) {
            Ok(())
        } else {
            Err(LightingItemError::BadFan)
        }
    }
}

/// A catalogue effect on a clip, with its page parameters (`depth`,
/// `duty`), its loop length in bars, and its MAtricks: `tricks` replace
/// the effect's own chain, `trick_preset` names one of the show library's
/// trick presets (applied first, as `TrickPreset::apply` does), `timing`
/// is over both.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EffectRef {
    pub effect: String,
    #[serde(default)]
    pub bars: Option<f64>,
    #[serde(default)]
    pub params: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tricks: Option<Vec<Trick>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trick_preset: Option<String>,
    #[serde(default, skip_serializing_if = "TimingOverride::is_default")]
    pub timing: TimingOverride,
}

impl EffectRef {
    /// The effect `name` as the catalogue has it.
    pub fn named(name: impl Into<String>) -> EffectRef {
        EffectRef {
            effect: name.into(),
            ..EffectRef::default()
        }
    }
}

/// Palettes applied together on the clip's target, and the effects that
/// ride on them: the palette × target atom of the Ignition plan (#868)
/// as a timeline clip. Each is optional; a clip names at least one.
///
/// The effects are in the same clip as the palettes on purpose: an
/// effect that moves relative to the palette's aim (a sway, a pan sweep
/// on a focus point) or modulates its level works on the values it rides
/// on, so the two are worked out together, as one cue part is.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Palettes {
    /// A colour by name: a scheme slot (`Primary`), a named colour, or a
    /// colour split.
    #[serde(default)]
    pub colour: Option<String>,
    /// A focus point by name.
    #[serde(default)]
    pub position: Option<String>,
    /// A beam preset by name.
    #[serde(default)]
    pub beam: Option<String>,
    /// The intensity, 0 to 1.
    #[serde(default)]
    pub level: Option<f64>,
    /// An aim as a direction in the room, every beam parallel to it
    /// (where a focus point would make them converge): the cue engine's
    /// `FocusDirection`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<patch::Vec3>,
    /// The aim moved by this much, in metres, over whatever it is: the cue
    /// engine's `FocusDelta` (a nod down, a lean toward the audience).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nudge: Option<patch::Vec3>,
    /// Effects over the palettes, in order (a later one wins where two
    /// set the same thing).
    #[serde(default)]
    pub effects: Vec<EffectRef>,
}

impl Palettes {
    /// Names nothing at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Palettes::default()
    }

    fn check(&self) -> Result<(), LightingItemError> {
        let names = [&self.colour, &self.position, &self.beam];
        if names.iter().any(|n| n.as_ref().is_some_and(|n| n.trim().is_empty())) || self.effects.iter().any(|e| e.effect.trim().is_empty())
        {
            return Err(LightingItemError::NoName);
        }
        let finite = |v: &patch::Vec3| v.x.is_finite() && v.y.is_finite() && v.z.is_finite();
        if [self.direction, self.nudge].iter().flatten().any(|v| !finite(v)) {
            return Err(LightingItemError::BadParameter);
        }
        if let Some(level) = self.level
            && !(0.0..=1.0).contains(&level)
        {
            return Err(LightingItemError::IntensityOutOfRange { intensity: level });
        }
        if self
            .effects
            .iter()
            .any(|e| e.bars.is_some_and(|b| !(b.is_finite() && b > 0.0)) || e.params.values().any(|v| !v.is_finite()))
        {
            return Err(LightingItemError::BadParameter);
        }
        for effect in &self.effects {
            check_matricks(effect.trick_preset.as_ref(), &effect.timing)?;
        }
        Ok(())
    }
}

/// Which palette a preset is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PresetKind {
    Colour,
    Position,
    Beam,
    /// Several palettes at once, with effects riding on them: the
    /// preset's [`Palettes`].
    Set,
}

/// What a clip plays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "content", rename_all = "snake_case")]
pub enum ClipContent {
    /// A cue of the show: its values and parts, as its cue list has it.
    Cue { list: CueListId, cue: CueId },
    /// A profile look by name (a Daslight scene).
    Look { look: String },
    /// A catalogue effect, with its page parameters (`depth`, `duty`), its
    /// loop length in bars and its MAtricks (as [`EffectRef`]'s).
    Effect {
        effect: String,
        #[serde(default)]
        bars: Option<f64>,
        #[serde(default)]
        params: BTreeMap<String, f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tricks: Option<Vec<Trick>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        trick_preset: Option<String>,
        #[serde(default, skip_serializing_if = "TimingOverride::is_default")]
        timing: TimingOverride,
    },
    /// A palette entry: a colour, a position or a beam look by `name`;
    /// or, of kind [`PresetKind::Set`], the `palettes` together (a colour,
    /// a position, a beam look, a level and the effects that ride on
    /// them: the palette × target atom of the Ignition plan, #868), `name`
    /// then being what the clip is called. A set holding no palettes of
    /// its own plays the show library's scene `name` (`show::Library::
    /// scenes`), as a myDMX super scene's block plays a bank's scene: the
    /// scene changed in the library changes everywhere it plays, and the
    /// song moved to another library plays that library's scene.
    Preset {
        kind: PresetKind,
        name: String,
        #[serde(default, skip_serializing_if = "Palettes::is_empty")]
        palettes: Palettes,
    },
    /// Another lighting item, played inside this one.
    Item { item: ItemId },
    /// A press of the desk (#1149 step 4): the entry `entry`, by name, of
    /// the column the clip's lane plays ([`Lane::column`]), selected for
    /// as long as the clip lasts, exactly as a hand selecting it would.
    /// The clip's intensity, speed and phase are the press's level, rate
    /// and phase. The desk resolves it (`desk-items`); on a lane that plays
    /// no column, or of an entry its column doesn't have, it plays nothing.
    Press { entry: String },
    /// A step of cue list `list`: GO, a cue by name or a release, as an
    /// operator would press it there. The cue it comes to plays until the
    /// list's next step in the item, or the item's end, whatever the
    /// clip's own length ([`resolved`]).
    Step { list: CueListId, step: ListStep },
}

impl ClipContent {
    /// The catalogue effect `name`, as the catalogue has it.
    pub fn effect(name: impl Into<String>, bars: Option<f64>) -> ClipContent {
        ClipContent::Effect {
            effect: name.into(),
            bars,
            params: BTreeMap::new(),
            tricks: None,
            trick_preset: None,
            timing: TimingOverride::default(),
        }
    }

    /// A preset of kind [`PresetKind::Set`]: palettes together.
    #[must_use]
    pub fn is_set(&self) -> bool {
        matches!(self, ClipContent::Preset { kind: PresetKind::Set, .. })
    }

    /// The palettes a set plays, if it is one.
    #[must_use]
    pub fn set(&self) -> Option<&Palettes> {
        match self {
            ClipContent::Preset {
                kind: PresetKind::Set,
                palettes,
                ..
            } => Some(palettes),
            _ => None,
        }
    }
}

/// How a clip's values meet what's under them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Blend {
    /// The latest takes over what it sets; dimmers are highest-wins within
    /// one priority (the show's own rule).
    #[default]
    Ltp,
    /// Highest wins on every level-like attribute.
    Htp,
    /// Added to what's under it (a relative layer: a tilt wave on a
    /// position).
    Add,
    /// Taken away from what's under it, never below dark.
    Subtract,
    /// The levels under it times its own, on the fixtures it lights: half
    /// a level halves what's there. Its colours and aims do nothing.
    Multiply,
    /// What's under it, seen through its light: the levels under it times
    /// its own on every fixture it plays on, one it leaves unlit dark. Its
    /// colours and aims do nothing.
    Mask,
}

impl Blend {
    /// It works on the levels under it alone ([`Blend::Multiply`],
    /// [`Blend::Mask`]).
    #[must_use]
    pub fn scales(self) -> bool {
        matches!(self, Blend::Multiply | Blend::Mask)
    }
}

/// What of a fixture the clips of a lane set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Attributes {
    #[default]
    All,
    Colour,
    Position,
    /// Zoom, focus, iris, gobo, strobe and whatever else shapes the beam.
    Beam,
    /// The dimmer.
    Intensity,
}

impl Attributes {
    #[expect(clippy::trivially_copy_pass_by_ref, reason = "serde's skip_serializing_if requires fn(&T) -> bool")]
    fn is_all(&self) -> bool {
        *self == Attributes::All
    }

    /// Whether a lane of these sets `attribute`.
    #[must_use]
    pub fn sets(self, attribute: &fixture::Attribute) -> bool {
        use fixture::Attribute as A;
        let its = match attribute {
            A::Dimmer => Attributes::Intensity,
            A::Pan | A::Tilt | A::PanFine | A::TiltFine => Attributes::Position,
            A::ColorAdd { .. } | A::ColorWheel { .. } => Attributes::Colour,
            A::GoboWheel { .. } | A::Zoom | A::Focus | A::Iris | A::Strobe | A::Custom(_) => Attributes::Beam,
        };
        self == Attributes::All || self == its
    }

    /// What a lane of `inner` inside a lane of these sets; `None` for
    /// nothing at all.
    #[must_use]
    pub fn and(self, inner: Attributes) -> Option<Attributes> {
        match (self, inner) {
            (Attributes::All, one) | (one, Attributes::All) => Some(one),
            (a, b) => (a == b).then_some(a),
        }
    }

    /// Whether `content` can do anything on a lane of these: a colour, a
    /// position or a beam preset sets that alone.
    fn takes(self, content: &ClipContent) -> bool {
        let its = match content {
            ClipContent::Preset { kind, .. } => match kind {
                PresetKind::Colour => Attributes::Colour,
                PresetKind::Position => Attributes::Position,
                PresetKind::Beam => Attributes::Beam,
                PresetKind::Set => return true,
            },
            _ => return true,
        };
        self == Attributes::All || self == its
    }
}

/// One lane of an item's timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Lane {
    pub id: LaneId,
    pub name: String,
    /// When set, every clip on the lane plays on these fixtures.
    pub target: Option<Target>,
    /// Plays nothing (Daslight's `DASTLMUTED`).
    pub muted: bool,
    /// Its clips can't be changed (Daslight's `DASTLLOCKED`).
    pub locked: bool,
    /// The desk column it plays (#1149 step 4): its clips are presses of
    /// that column's entries ([`ClipContent::Press`]), and while the
    /// timeline plays them the column is the timeline's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<ColumnId>,
    /// What its clips set of the fixtures: everything, or one family
    /// alone, so a colour lane and a position lane don't fight.
    #[serde(default, skip_serializing_if = "Attributes::is_all")]
    pub attributes: Attributes,
}

impl Lane {
    pub fn new(id: LaneId, name: impl Into<String>) -> Lane {
        Lane {
            id,
            name: name.into(),
            target: None,
            muted: false,
            locked: false,
            column: None,
            attributes: Attributes::All,
        }
    }
}

/// One clip on a lane. Times are beats from the start of the item's
/// content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Clip {
    pub id: ClipId,
    pub lane: LaneId,
    pub start: f64,
    pub length: f64,
    pub content: ClipContent,
    /// How far into its content it starts, in beats of content
    /// (Daslight's `POSITION`).
    pub offset: f64,
    /// On a clip of its item's cue stack ([`Clip::stacks`]), the stack's
    /// crossfade into the take it starts, over this many beats
    /// ([`LightingItem::takes`]); on another palettes clip that starts
    /// where a palettes clip before it on its lane ends, a crossfade from
    /// that clip ([`LightingItem::follows`]); otherwise its level rises
    /// from nothing over them.
    pub fade_in: f64,
    pub fade_out: f64,
    /// How fast its content plays: 1 as written, 2 twice as fast.
    pub speed: f64,
    /// Where in its cycle a looping effect starts, 0 to 1.
    pub phase: f64,
    /// 0 to 1: scales what it does to dimmers.
    pub intensity: f64,
    pub blend: Blend,
    /// Higher is on top: a clip only overrides one at its priority or
    /// below (Daslight's `LTPPRIORITY`; 2 is its normal).
    pub priority: u8,
    /// Its content repeats until the clip ends (Daslight's `ALLOWLOOP`),
    /// every `loop_beats` beats of content if given, else the content's own
    /// length (a nested item's).
    pub looped: bool,
    pub loop_beats: Option<f64>,
    pub muted: bool,
    /// Who it plays on, over its lane's target.
    #[serde(default)]
    pub target: Option<Target>,
    /// A palettes clip that tracks takes over from the palettes clip
    /// before it on its lane (ending where it starts) and keeps what it
    /// doesn't set itself, as a cue that doesn't block keeps what the cue
    /// before it set: [`LightingItem::follows`]. In the item's cue stack
    /// ([`LightingItem::takes`]) a take tracks when every clip starting
    /// there tracks (a look's included).
    #[serde(default)]
    pub tracks: bool,
    /// Its fade and delay spread across the fixtures it plays on, over
    /// units of the fan's own tricks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fan: Option<ClipFan>,
    /// Its envelopes: points in beats from its start, each `param`'s own
    /// curve. A point may be before its start or after its end: the curve
    /// goes on there, for a clip cut or drawn out.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub envelopes: BTreeMap<ClipParam, Vec<curve::Point>>,
    /// The part of another item it goes with: it plays where that is, and
    /// moves, stretches and is cut with it ([`resolved`]). Its own start
    /// and length are where it was pinned, and where it stays when that
    /// item is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin: Option<Pin>,
}

impl Clip {
    /// `content` on `lane` from `start` for `length` beats, at full
    /// intensity, normal speed, priority 2, no fades.
    pub fn new(id: ClipId, lane: LaneId, start: f64, length: f64, content: ClipContent) -> Clip {
        Clip {
            id,
            lane,
            start,
            length,
            content,
            offset: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            speed: 1.0,
            phase: 0.0,
            intensity: 1.0,
            blend: Blend::Ltp,
            priority: 2,
            looped: false,
            loop_beats: None,
            muted: false,
            target: None,
            tracks: false,
            fan: None,
            envelopes: BTreeMap::new(),
            pin: None,
        }
    }

    /// Where it ends, in beats.
    #[must_use]
    pub fn end(&self) -> f64 {
        self.start + self.length
    }

    /// It plays in its item's cue stack ([`LightingItem::takes`]): a set
    /// of palettes or a look, unmuted and played as written (full
    /// intensity, normal speed, the latest-takes-over blend at the normal
    /// priority, from its start, not looped, no fade out). Its fade in is
    /// then the stack's crossfade, not a rise of its level. A clip with an
    /// envelope isn't played as written; nor does one stack on a lane that
    /// sets one family of attributes ([`LightingItem::stacks`]).
    #[must_use]
    pub fn stacks(&self) -> bool {
        let one = |x: f64| (x - 1.0).abs() < f64::EPSILON;
        (self.content.is_set() || matches!(self.content, ClipContent::Look { .. }))
            && !self.muted
            && self.blend == Blend::Ltp
            && self.priority == NORMAL_PRIORITY
            && one(self.intensity)
            && one(self.speed)
            && self.offset == 0.0
            && !self.looped
            && self.fade_out == 0.0
            && self.fan.is_none()
            && self.envelopes.is_empty()
    }

    fn check(&self) -> Result<(), LightingItemError> {
        let id = self.id;
        let finite = [
            self.start,
            self.length,
            self.offset,
            self.fade_in,
            self.fade_out,
            self.speed,
            self.phase,
            self.intensity,
        ];
        if finite.iter().any(|v| !v.is_finite()) || self.loop_beats.is_some_and(|b| !b.is_finite()) {
            return Err(LightingItemError::NotFinite { clip: id });
        }
        if self.start < 0.0 || self.offset < 0.0 {
            return Err(LightingItemError::BeforeTheStart { clip: id });
        }
        if self.length <= 0.0 || self.loop_beats.is_some_and(|b| b <= 0.0) {
            return Err(LightingItemError::Empty { clip: id });
        }
        if self.fade_in < 0.0 || self.fade_out < 0.0 || self.fade_in + self.fade_out > self.length {
            return Err(LightingItemError::FadesDontFit { clip: id });
        }
        if !(MIN_SPEED..=MAX_SPEED).contains(&self.speed) {
            return Err(LightingItemError::SpeedOutOfRange { speed: self.speed });
        }
        if !(0.0..=1.0).contains(&self.phase) {
            return Err(LightingItemError::PhaseOutOfRange { phase: self.phase });
        }
        if !(0.0..=1.0).contains(&self.intensity) {
            return Err(LightingItemError::IntensityOutOfRange { intensity: self.intensity });
        }
        if let Some(target) = &self.target {
            check_target(target, false)?;
        }
        if let Some(fan) = &self.fan {
            fan.check()?;
        }
        if self
            .envelopes
            .iter()
            .any(|(param, points)| points.is_empty() || !param.allows(points))
        {
            return Err(LightingItemError::BadEnvelope { clip: id });
        }
        if self.pin.is_some_and(|pin| !pin.is_valid()) {
            return Err(LightingItemError::BadPin { clip: id });
        }
        check_content(&self.content)
    }
}

fn check_content(content: &ClipContent) -> Result<(), LightingItemError> {
    let name = match content {
        ClipContent::Look { look } => look,
        ClipContent::Effect {
            effect,
            bars,
            params,
            trick_preset,
            timing,
            ..
        } => {
            if bars.is_some_and(|b| !(b.is_finite() && b > 0.0)) || params.values().any(|v| !v.is_finite()) {
                return Err(LightingItemError::BadParameter);
            }
            check_matricks(trick_preset.as_ref(), timing)?;
            effect
        }
        ClipContent::Preset {
            kind: PresetKind::Set,
            name,
            palettes,
        } => {
            palettes.check()?;
            name
        }
        ClipContent::Preset { name, palettes, .. } => {
            if !palettes.is_empty() {
                return Err(LightingItemError::PalettesOnASinglePreset);
            }
            name
        }
        ClipContent::Press { entry } => entry,
        ClipContent::Cue { .. } | ClipContent::Item { .. } | ClipContent::Step { .. } => return Ok(()),
    };
    if name.trim().is_empty() {
        Err(LightingItemError::NoName)
    } else {
        Ok(())
    }
}

/// A lighting item's own fields: its lanes, top to bottom, and its clips.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LightingItem {
    pub lanes: Vec<Lane>,
    /// By id.
    pub clips: BTreeMap<ClipId, Clip>,
}

impl LightingItem {
    #[must_use]
    pub fn lane(&self, id: LaneId) -> Option<&Lane> {
        self.lanes.iter().find(|lane| lane.id == id)
    }

    #[must_use]
    pub fn clip(&self, id: ClipId) -> Option<&Clip> {
        self.clips.get(&id)
    }

    /// `clip`, one of its own, plays in its cue stack: it
    /// [stacks](Clip::stacks), on a lane that sets every attribute.
    #[must_use]
    pub fn stacks(&self, clip: &Clip) -> bool {
        clip.stacks() && self.lane(clip.lane).is_some_and(|lane| lane.attributes == Attributes::All)
    }

    /// The clips on `lane`, by start.
    pub fn clips_on(&self, lane: LaneId) -> impl Iterator<Item = &Clip> {
        let mut clips: Vec<&Clip> = self.clips.values().filter(|clip| clip.lane == lane).collect();
        clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        clips.into_iter()
    }

    /// The clips on `lane`, by start, as [`clips_on`](Self::clips_on) has
    /// them (two starting together by id), without allocating: each next
    /// one found by a pass over the clips, for a walk made every frame.
    pub fn clips_in_order(&self, lane: LaneId) -> impl Iterator<Item = &Clip> {
        let after = |clip: &Clip, last: Option<&Clip>| {
            last.is_none_or(|last| clip.start.total_cmp(&last.start).then(clip.id.cmp(&last.id)).is_gt())
        };
        let mut last: Option<&Clip> = None;
        core::iter::from_fn(move || {
            let next = self
                .clips
                .values()
                .filter(|clip| clip.lane == lane && after(clip, last))
                .min_by(|a, b| a.start.total_cmp(&b.start).then(a.id.cmp(&b.id)))?;
            last = Some(next);
            Some(next)
        })
    }

    /// Where its last clip ends, in beats: its content's length.
    #[must_use]
    pub fn length(&self) -> f64 {
        self.clips.values().map(Clip::end).fold(0.0, f64::max)
    }

    /// The fields, read from an item's data. `None` when a field is
    /// missing, the wrong type or out of range, or a clip's lane is gone.
    #[must_use]
    pub fn from_data(data: &item::KindData) -> Option<LightingItem> {
        data::read(data)
    }

    /// The fields as an item's data: one field per fact.
    #[must_use]
    pub fn to_data(&self) -> item::KindData {
        data::write(self)
    }

    /// A lighting item holding this, on `track` at `position` for `length`
    /// seconds.
    #[must_use]
    pub fn item(&self, id: ItemId, track: track::TrackId, position: f64, length: f64) -> Item {
        Item {
            data: self.to_data(),
            ..Item::new(id, track, KIND, position, length)
        }
    }

    fn check_overlap(&self, clip: &Clip) -> Result<(), LightingItemError> {
        let overlapping = self
            .clips
            .values()
            .filter(|other| other.id != clip.id && other.lane == clip.lane)
            .find(|other| other.start < clip.end() && clip.start < other.end());
        match overlapping {
            Some(other) => Err(LightingItemError::ClipsOverlap {
                clip: clip.id,
                with: other.id,
            }),
            None => Ok(()),
        }
    }

    fn unlocked(&self, lane: LaneId) -> Result<&Lane, LightingItemError> {
        let lane = self.lane(lane).ok_or(LightingItemError::NoSuchLane { lane })?;
        if lane.locked {
            Err(LightingItemError::LaneLocked { lane: lane.id })
        } else {
            Ok(lane)
        }
    }

    fn editable(&self, clip: ClipId) -> Result<&Clip, LightingItemError> {
        let found = self.clip(clip).ok_or(LightingItemError::NoSuchClip { clip })?;
        self.unlocked(found.lane)?;
        Ok(found)
    }

    /// Put `clip` in, checked: its lane is there and unlocked, its values
    /// are in range and it overlaps nothing on its lane.
    fn put(&mut self, clip: Clip) -> Result<(), LightingItemError> {
        clip.check()?;
        if !self.unlocked(clip.lane)?.attributes.takes(&clip.content) {
            return Err(LightingItemError::NotOnThisLane {
                clip: clip.id,
                lane: clip.lane,
            });
        }
        self.check_overlap(&clip)?;
        self.clips.insert(clip.id, clip);
        Ok(())
    }

    fn lane_index(&self, lane: LaneId) -> Result<usize, LightingItemError> {
        self.lanes
            .iter()
            .position(|l| l.id == lane)
            .ok_or(LightingItemError::NoSuchLane { lane })
    }

    /// This item after `edit`, or why it's refused. Nested items are
    /// checked by [`LightingItemAction::to_item_actions`], which sees them.
    pub fn apply(&self, edit: &Edit) -> Result<LightingItem, LightingItemError> {
        let mut next = self.clone();
        match edit {
            Edit::AddLane { lane, name, index } => {
                if self.lane(*lane).is_some() {
                    return Err(LightingItemError::LaneTaken { lane: *lane });
                }
                next.lanes.insert((*index).min(next.lanes.len()), Lane::new(*lane, name.clone()));
            }
            Edit::RemoveLane { lane } => {
                let at = self.lane_index(*lane)?;
                self.unlocked(*lane)?;
                next.lanes.remove(at);
                next.clips.retain(|_, clip| clip.lane != *lane);
            }
            Edit::RenameLane { lane, name } => next.lanes[self.lane_index(*lane)?].name.clone_from(name),
            Edit::SetLaneTarget { lane, target } => {
                if let Some(target) = target {
                    check_target(target, false)?;
                }
                next.lanes[self.lane_index(*lane)?].target.clone_from(target);
            }
            Edit::MoveLane { lane, index } => {
                let at = self.lane_index(*lane)?;
                let moved = next.lanes.remove(at);
                next.lanes.insert((*index).min(next.lanes.len()), moved);
            }
            Edit::SetLaneColumn { lane, column } => next.lanes[self.lane_index(*lane)?].column = *column,
            Edit::SetLaneAttributes { lane, attributes } => {
                let at = self.lane_index(*lane)?;
                if let Some(clip) = self.clips.values().find(|c| c.lane == *lane && !attributes.takes(&c.content)) {
                    return Err(LightingItemError::NotOnThisLane {
                        clip: clip.id,
                        lane: *lane,
                    });
                }
                next.lanes[at].attributes = *attributes;
            }
            Edit::SetLaneMuted { lane, muted } => next.lanes[self.lane_index(*lane)?].muted = *muted,
            Edit::SetLaneLocked { lane, locked } => next.lanes[self.lane_index(*lane)?].locked = *locked,
            Edit::AddClip { clip } => {
                if self.clip(clip.id).is_some() {
                    return Err(LightingItemError::ClipTaken { clip: clip.id });
                }
                next.put(clip.clone())?;
            }
            Edit::MoveClip { clip, lane, start } => {
                let moved = Clip {
                    lane: *lane,
                    start: *start,
                    // Put somewhere by hand, it no longer goes with its item.
                    pin: None,
                    ..self.editable(*clip)?.clone()
                };
                next.put(moved)?;
            }
            Edit::ResizeClip { clip, start, end } => {
                // Moving the start keeps the content where it was on the
                // timeline: the offset moves with it.
                let old = self.editable(*clip)?;
                let resized = Clip {
                    start: *start,
                    length: end - start,
                    pin: None,
                    ..old.started_later(start - old.start)
                };
                next.put(resized)?;
            }
            Edit::SplitClip { clip, at, new_id } => {
                let old = self.editable(*clip)?;
                if self.clip(*new_id).is_some() {
                    return Err(LightingItemError::ClipTaken { clip: *new_id });
                }
                if !(*at > old.start + old.fade_in && *at < old.end() - old.fade_out) {
                    return Err(LightingItemError::NotInsideClip { clip: *clip, at: *at });
                }
                // Each half goes with its half of what the clip went with.
                let into = at - old.start;
                let halves = old.pin.map(|pin| {
                    let left = Pin {
                        length: pin.length * into / old.length,
                        ..pin
                    };
                    let right = Pin {
                        at: pin.at + left.length,
                        length: pin.length - left.length,
                        ..pin
                    };
                    (left, right)
                });
                let left = Clip {
                    length: into,
                    fade_out: 0.0,
                    pin: halves.map(|(left, _)| left),
                    ..old.clone()
                };
                let right = Clip {
                    id: *new_id,
                    start: *at,
                    fade_in: 0.0,
                    pin: halves.map(|(_, right)| right),
                    ..old.started_later(into)
                };
                next.clips.insert(left.id, left);
                next.put(right)?;
            }
            Edit::DuplicateClip { clip, new_id, lane, start } => {
                let old = self.clip(*clip).ok_or(LightingItemError::NoSuchClip { clip: *clip })?;
                if self.clip(*new_id).is_some() {
                    return Err(LightingItemError::ClipTaken { clip: *new_id });
                }
                next.put(Clip {
                    id: *new_id,
                    lane: *lane,
                    start: *start,
                    pin: None,
                    ..old.clone()
                })?;
            }
            Edit::DeleteClip { clip } => {
                self.editable(*clip)?;
                next.clips.remove(clip);
            }
            Edit::SetClipContent { clip, content } => {
                next.put(Clip {
                    content: content.clone(),
                    ..self.editable(*clip)?.clone()
                })?;
            }
            Edit::SetClipFades { clip, fade_in, fade_out } => {
                next.put(Clip {
                    fade_in: *fade_in,
                    fade_out: *fade_out,
                    ..self.editable(*clip)?.clone()
                })?;
            }
            Edit::SetClipSpeed { clip, speed, phase } => {
                next.put(Clip {
                    speed: *speed,
                    phase: *phase,
                    ..self.editable(*clip)?.clone()
                })?;
            }
            Edit::SetClipIntensity { clip, intensity } => {
                next.put(Clip {
                    intensity: *intensity,
                    ..self.editable(*clip)?.clone()
                })?;
            }
            Edit::SetClipBlend { clip, blend, priority } => {
                next.put(Clip {
                    blend: *blend,
                    priority: *priority,
                    ..self.editable(*clip)?.clone()
                })?;
            }
            Edit::SetClipLoop { clip, looped, loop_beats } => {
                next.put(Clip {
                    looped: *looped,
                    loop_beats: *loop_beats,
                    ..self.editable(*clip)?.clone()
                })?;
            }
            Edit::SetClipMuted { clip, muted } => {
                next.put(Clip {
                    muted: *muted,
                    ..self.editable(*clip)?.clone()
                })?;
            }
            Edit::SetClipTarget { clip, target } => {
                next.put(Clip {
                    target: target.clone(),
                    ..self.editable(*clip)?.clone()
                })?;
            }
            Edit::SetClipTracks { clip, tracks } => {
                next.put(Clip {
                    tracks: *tracks,
                    ..self.editable(*clip)?.clone()
                })?;
            }
            Edit::SetEffectParam { clip, name, value } => {
                if name.trim().is_empty() {
                    return Err(LightingItemError::NoName);
                }
                let mut changed = self.editable(*clip)?.clone();
                let ClipContent::Effect { params, .. } = &mut changed.content else {
                    return Err(LightingItemError::NotAnEffect { clip: *clip });
                };
                params.insert(name.clone(), *value);
                next.put(changed)?;
            }
            Edit::SetEffectTricks {
                clip,
                tricks,
                trick_preset,
            } => {
                let mut changed = self.editable(*clip)?.clone();
                let ClipContent::Effect {
                    tricks: own,
                    trick_preset: preset,
                    ..
                } = &mut changed.content
                else {
                    return Err(LightingItemError::NotAnEffect { clip: *clip });
                };
                own.clone_from(tricks);
                preset.clone_from(trick_preset);
                next.put(changed)?;
            }
            Edit::SetEffectTiming { clip, timing } => {
                let mut changed = self.editable(*clip)?.clone();
                let ClipContent::Effect { timing: own, .. } = &mut changed.content else {
                    return Err(LightingItemError::NotAnEffect { clip: *clip });
                };
                *own = *timing;
                next.put(changed)?;
            }
            Edit::SetPaletteEffectTricks {
                clip,
                index,
                tricks,
                trick_preset,
            } => {
                let mut changed = self.editable(*clip)?.clone();
                let effect = palette_effect(&mut changed, *index)?;
                effect.tricks.clone_from(tricks);
                effect.trick_preset.clone_from(trick_preset);
                next.put(changed)?;
            }
            Edit::SetPaletteEffectTiming { clip, index, timing } => {
                let mut changed = self.editable(*clip)?.clone();
                palette_effect(&mut changed, *index)?.timing = *timing;
                next.put(changed)?;
            }
            Edit::SetClipEnvelope { clip, param, points } => {
                let mut changed = self.editable(*clip)?.clone();
                if points.is_empty() {
                    changed.envelopes.remove(param);
                } else if *param == ClipParam::Size && !matches!(changed.content, ClipContent::Effect { .. }) {
                    return Err(LightingItemError::NotAnEffect { clip: *clip });
                } else {
                    changed.envelopes.insert(*param, points.clone());
                }
                next.put(changed)?;
            }
            Edit::SetClipPin { clip, pin } => {
                next.put(Clip {
                    pin: *pin,
                    ..self.editable(*clip)?.clone()
                })?;
            }
            Edit::SetClipFan { clip, fan } => {
                next.put(Clip {
                    fan: fan.clone(),
                    ..self.editable(*clip)?.clone()
                })?;
            }
        }
        Ok(next)
    }

    /// The items this one plays inside itself, directly.
    pub fn nested(&self) -> impl Iterator<Item = ItemId> + '_ {
        self.clips.values().filter_map(|clip| match clip.content {
            ClipContent::Item { item } => Some(item),
            _ => None,
        })
    }
}

/// Effect `index` of a palettes clip's set.
fn palette_effect(clip: &mut Clip, index: usize) -> Result<&mut EffectRef, LightingItemError> {
    let id = clip.id;
    match &mut clip.content {
        ClipContent::Preset {
            kind: PresetKind::Set,
            palettes,
            ..
        } => palettes
            .effects
            .get_mut(index)
            .ok_or(LightingItemError::NoSuchEffect { clip: id, index }),
        _ => Err(LightingItemError::NoSuchEffect { clip: id, index }),
    }
}

/// One change to a lighting item's timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "edit", rename_all = "snake_case")]
pub enum Edit {
    /// A new lane at `index` (the bottom if past it).
    AddLane {
        lane: LaneId,
        name: String,
        index: usize,
    },
    /// A lane goes, with its clips.
    RemoveLane {
        lane: LaneId,
    },
    RenameLane {
        lane: LaneId,
        name: String,
    },
    /// Who every clip on the lane plays on, or nobody in particular.
    SetLaneTarget {
        lane: LaneId,
        target: Option<Target>,
    },
    MoveLane {
        lane: LaneId,
        index: usize,
    },
    /// The desk column the lane plays, its clips presses of its entries;
    /// `None` for none.
    SetLaneColumn {
        lane: LaneId,
        column: Option<ColumnId>,
    },
    SetLaneMuted {
        lane: LaneId,
        muted: bool,
    },
    SetLaneLocked {
        lane: LaneId,
        locked: bool,
    },
    AddClip {
        clip: Clip,
    },
    /// Onto another lane, or to another start, keeping its length.
    MoveClip {
        clip: ClipId,
        lane: LaneId,
        start: f64,
    },
    /// New start and end; its content stays where it was in time.
    ResizeClip {
        clip: ClipId,
        start: f64,
        end: f64,
    },
    /// Cut in two at `at`; the right half is `new_id`.
    SplitClip {
        clip: ClipId,
        at: f64,
        new_id: ClipId,
    },
    DuplicateClip {
        clip: ClipId,
        new_id: ClipId,
        lane: LaneId,
        start: f64,
    },
    DeleteClip {
        clip: ClipId,
    },
    /// Play something else.
    SetClipContent {
        clip: ClipId,
        content: ClipContent,
    },
    SetClipFades {
        clip: ClipId,
        fade_in: f64,
        fade_out: f64,
    },
    SetClipSpeed {
        clip: ClipId,
        speed: f64,
        phase: f64,
    },
    SetClipIntensity {
        clip: ClipId,
        intensity: f64,
    },
    SetClipBlend {
        clip: ClipId,
        blend: Blend,
        priority: u8,
    },
    SetClipLoop {
        clip: ClipId,
        looped: bool,
        loop_beats: Option<f64>,
    },
    SetClipMuted {
        clip: ClipId,
        muted: bool,
    },
    SetEffectParam {
        clip: ClipId,
        name: String,
        value: f64,
    },
    /// Who the clip plays on, over its lane's target; `None` for the lane's.
    SetClipTarget {
        clip: ClipId,
        target: Option<Target>,
    },
    /// Whether a palettes clip keeps what the clip before it set.
    SetClipTracks {
        clip: ClipId,
        tracks: bool,
    },
    /// An effect clip's tricks (`None`: the effect's own) and trick
    /// preset (`None`: none).
    SetEffectTricks {
        clip: ClipId,
        tricks: Option<Vec<Trick>>,
        trick_preset: Option<String>,
    },
    /// An effect clip's timing over the effect's own.
    SetEffectTiming {
        clip: ClipId,
        timing: TimingOverride,
    },
    /// [`Edit::SetEffectTricks`] for effect `index` of a palettes clip.
    SetPaletteEffectTricks {
        clip: ClipId,
        index: usize,
        tricks: Option<Vec<Trick>>,
        trick_preset: Option<String>,
    },
    /// [`Edit::SetEffectTiming`] for effect `index` of a palettes clip.
    SetPaletteEffectTiming {
        clip: ClipId,
        index: usize,
        timing: TimingOverride,
    },
    /// What the lane's clips set: everything, or one family of attributes.
    SetLaneAttributes {
        lane: LaneId,
        attributes: Attributes,
    },
    /// The clip's envelope of `param`, whole: its points in time order, in
    /// beats from the clip's start; none for no envelope.
    SetClipEnvelope {
        clip: ClipId,
        param: ClipParam,
        points: Vec<curve::Point>,
    },
    /// The part of another item the clip goes with ([`Pin::of`] where it is
    /// now), or none.
    SetClipPin {
        clip: ClipId,
        pin: Option<Pin>,
    },
    /// The clip's fade and delay fan, or none.
    SetClipFan {
        clip: ClipId,
        fan: Option<ClipFan>,
    },
}

/// Everything anyone can do to lighting items beyond what any item allows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
pub enum LightingItemAction {
    /// Change one lighting item's timeline.
    EditLighting { id: ItemId, edit: Edit },
    /// Move `clips` into a new lighting item `new_item`, played by one clip
    /// `new_clip` on `lane` in their place (Daslight: a Super Scene made
    /// of blocks). The new item sits on the same track at the same time;
    /// its clips keep their times relative to the first of them.
    GroupClips {
        id: ItemId,
        clips: Vec<ClipId>,
        new_item: ItemId,
        new_clip: ClipId,
        lane: LaneId,
    },
}

/// What anyone can read of lighting items: `lighting_item_read.*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum LightingItemRead {
    /// The clips of lighting item `item` that no press of the show's desk
    /// could play (#1149 step 4): every clip that isn't a press
    /// ([`ClipContent::Press`]), every press on a lane that plays no
    /// column of the desk or of an entry its column doesn't have. Their
    /// ids, in order: none for a show written as presses.
    Unreachable { item: ItemId },
    /// Where the song's drums hit, from the markers the session holds (a
    /// marker named for a drum, `kick` or `snare 53%`, is an onset): per
    /// section, each onset's kind, strength, seconds, bar and beat in the
    /// bar and quarter-note beat; the counts; the onsets in no section and
    /// the band's other markers apart. No audio is read.
    DrumHits,
}

/// Why a lighting item action was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum LightingItemError {
    #[error("there's no item {}", id.0)]
    NoSuchItem { id: ItemId },
    #[error("item {} isn't a lighting item", id.0)]
    NotLighting { id: ItemId },
    #[error("item {} already exists", id.0)]
    ItemTaken { id: ItemId },
    #[error("there's no lane {}", lane.0)]
    NoSuchLane { lane: LaneId },
    #[error("there's already a lane {}", lane.0)]
    LaneTaken { lane: LaneId },
    #[error("lane {} is locked", lane.0)]
    LaneLocked { lane: LaneId },
    #[error("there's no clip {}", clip.0)]
    NoSuchClip { clip: ClipId },
    #[error("there's already a clip {}", clip.0)]
    ClipTaken { clip: ClipId },
    #[error("clip {} would overlap clip {} on its lane", clip.0, with.0)]
    ClipsOverlap { clip: ClipId, with: ClipId },
    #[error("clip {} would start before its item or its content", clip.0)]
    BeforeTheStart { clip: ClipId },
    #[error("clip {} would be empty", clip.0)]
    Empty { clip: ClipId },
    #[error("clip {}'s fades don't fit in it", clip.0)]
    FadesDontFit { clip: ClipId },
    #[error("clip {} has a time that isn't a finite number", clip.0)]
    NotFinite { clip: ClipId },
    #[error("a speed of {speed} is outside {MIN_SPEED} to {MAX_SPEED}")]
    SpeedOutOfRange { speed: f64 },
    #[error("a phase of {phase} is outside 0 to 1")]
    PhaseOutOfRange { phase: f64 },
    #[error("an intensity of {intensity} is outside 0 to 1")]
    IntensityOutOfRange { intensity: f64 },
    #[error("{at} isn't inside clip {}, clear of its fades", clip.0)]
    NotInsideClip { clip: ClipId, at: f64 },
    #[error("clip {} doesn't play an effect", clip.0)]
    NotAnEffect { clip: ClipId },
    #[error("an effect's bars and parameters are finite numbers, its bars above 0")]
    BadParameter,
    #[error("a look, effect, preset, group or role needs a name")]
    NoName,
    #[error("item {} would end up playing itself", id.0)]
    PlaysItself { id: ItemId },
    #[error("lighting items nest at most {MAX_NESTING} deep")]
    TooDeep,
    #[error("there are no clips to group")]
    NothingToGroup,
    #[error("only a preset of kind set carries palettes")]
    PalettesOnASinglePreset,
    #[error("clip {} has no effect {index} in its palettes", clip.0)]
    NoSuchEffect { clip: ClipId, index: usize },
    #[error("an effect's phases are finite degrees and its speed a finite BPM, 0 or more")]
    BadTiming,
    #[error("a fan's fades and delays are finite beats, 0 or more")]
    BadFan,
    #[error("clip {} sets what lane {} doesn't", clip.0, lane.0)]
    NotOnThisLane { clip: ClipId, lane: LaneId },
    #[error("clip {}'s envelope has a point out of order or out of its range", clip.0)]
    BadEnvelope { clip: ClipId },
    #[error("clip {} would go with no part of its item", clip.0)]
    BadPin { clip: ClipId },
}

fn lighting(items: &Items, id: ItemId) -> Result<(&Item, LightingItem), LightingItemError> {
    let item = items.get(id).ok_or(LightingItemError::NoSuchItem { id })?;
    let lighting = (item.kind == KIND)
        .then(|| LightingItem::from_data(&item.data))
        .flatten()
        .ok_or(LightingItemError::NotLighting { id })?;
    Ok((item, lighting))
}

/// How deep `id` nests, refusing a cycle back to `root` or a nest too deep.
fn depth(items: &Items, root: ItemId, id: ItemId, level: usize) -> Result<usize, LightingItemError> {
    if level > MAX_NESTING {
        return Err(LightingItemError::TooDeep);
    }
    if id == root && level > 0 {
        return Err(LightingItemError::PlaysItself { id: root });
    }
    let Ok((_, inner)) = lighting(items, id) else { return Ok(level) };
    inner
        .nested()
        .try_fold(level, |deepest, nested| Ok(deepest.max(depth(items, root, nested, level + 1)?)))
}

impl LightingItemAction {
    /// What this comes to as actions on items, or why it's refused.
    pub fn to_item_actions(&self, items: &Items) -> Result<Vec<ItemAction>, LightingItemError> {
        match self {
            LightingItemAction::EditLighting { id, edit } => {
                let (_, lighting_item) = lighting(items, *id)?;
                let mut next = lighting_item.apply(edit)?;
                // Played backwards, the item's later part is heard first.
                if let Edit::SplitClip { clip, new_id, .. } = edit
                    && let Some(whole) = lighting_item.clip(*clip).and_then(|clip| clip.pin)
                    && items.get(whole.item).is_some_and(Item::backwards)
                {
                    for (half, first) in [(clip, true), (new_id, false)] {
                        if let Some(pin) = next.clips.get_mut(half).and_then(|clip| clip.pin.as_mut()) {
                            pin.at = if first { whole.at + whole.length - pin.length } else { whole.at };
                        }
                    }
                }
                if let Edit::SetClipPin { pin: Some(pin), .. } = edit
                    && items.get(pin.item).is_none()
                {
                    return Err(LightingItemError::NoSuchItem { id: pin.item });
                }
                // A clip that plays an item must play a lighting one, and
                // not this one, however deep.
                for nested in next.nested() {
                    lighting(items, nested)?;
                    if nested == *id {
                        return Err(LightingItemError::PlaysItself { id: *id });
                    }
                    depth(items, *id, nested, 1)?;
                }
                Ok(alloc::vec![ItemAction::SetItemData {
                    id: *id,
                    data: next.to_data()
                }])
            }
            LightingItemAction::GroupClips {
                id,
                clips,
                new_item,
                new_clip,
                lane,
            } => {
                let (item, lighting_item) = lighting(items, *id)?;
                if items.get(*new_item).is_some() {
                    return Err(LightingItemError::ItemTaken { id: *new_item });
                }
                let grouped: Vec<&Clip> = clips.iter().map(|c| lighting_item.editable(*c)).collect::<Result<_, _>>()?;
                let first = grouped.iter().map(|c| c.start).fold(f64::INFINITY, f64::min);
                let last = grouped.iter().map(|c| c.end()).fold(0.0, f64::max);
                if grouped.is_empty() {
                    return Err(LightingItemError::NothingToGroup);
                }
                let mut inner = LightingItem::default();
                for clip in &grouped {
                    if inner.lane(clip.lane).is_none()
                        && let Some(lane) = lighting_item.lane(clip.lane)
                    {
                        inner.lanes.push(Lane {
                            locked: false,
                            ..lane.clone()
                        });
                    }
                    inner.clips.insert(
                        clip.id,
                        Clip {
                            start: clip.start - first,
                            // Times in a nested item are its own.
                            pin: None,
                            ..(*clip).clone()
                        },
                    );
                }
                let mut outer = lighting_item.clone();
                outer.clips.retain(|c, _| !clips.contains(c));
                outer.put(Clip::new(
                    *new_clip,
                    *lane,
                    first,
                    last - first,
                    ClipContent::Item { item: *new_item },
                ))?;
                let nested = Item {
                    id: *new_item,
                    data: inner.to_data(),
                    ..item.clone()
                };
                Ok(alloc::vec![
                    ItemAction::AddItem { item: nested },
                    ItemAction::SetItemData {
                        id: *id,
                        data: outer.to_data()
                    },
                ])
            }
        }
    }
}

/// The JSON Schema of [`LightingItemAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(LightingItemAction)
}

/// A name for a preset kind, as stored.
pub(crate) fn preset_name(kind: PresetKind) -> &'static str {
    match kind {
        PresetKind::Colour => "colour",
        PresetKind::Position => "position",
        PresetKind::Beam => "beam",
        PresetKind::Set => "set",
    }
}

pub(crate) fn preset_named(name: &str) -> Option<PresetKind> {
    [PresetKind::Colour, PresetKind::Position, PresetKind::Beam, PresetKind::Set]
        .into_iter()
        .find(|kind| preset_name(*kind) == name)
}

#[cfg(test)]
mod tests;
