//! What a cue holds besides its looks: values, timing per class of
//! attribute, move-in-black, what takes it; and the playback classes and
//! desk macros. Moved here from `light-show` (`cue.rs`, `step.rs`,
//! `profile.rs`) and `light-playback` (`playbacks.rs`), as they were.

use alloc::{string::String, vec::Vec};

use fixture::{Attribute, ChanId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Bars;

/// One fixture attribute's value within a cue — `value`'s unit depends on
/// `attr` (see the module doc): 0.0-1.0 for level-like attributes, degrees
/// for `Pan`/`Tilt`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CueValue {
    pub chan: ChanId,
    pub attr: Attribute,
    pub value: f32,
}

/// A cue's colour in the list, and optionally a short label beside it.
///
/// Drawing only. The colour is a CSS string the surface hands straight
/// to a stylesheet, because the list is the only thing that ever reads
/// it.
// r[impl cues.appearance]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Appearance {
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// The four classes cue timing is written against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AttrClass {
    Intensity,
    Colour,
    Position,
    Beam,
}

impl AttrClass {
    // r[impl cues.timing.per-attribute] - attribute to class
    #[must_use]
    pub const fn of(attr: &Attribute) -> Self {
        match attr {
            Attribute::Dimmer => Self::Intensity,
            Attribute::ColorAdd { .. } | Attribute::ColorWheel { .. } => Self::Colour,
            Attribute::Pan | Attribute::Tilt | Attribute::PanFine | Attribute::TiltFine => Self::Position,
            Attribute::Zoom
            | Attribute::Focus
            | Attribute::Iris
            | Attribute::Strobe
            | Attribute::GoboWheel { .. }
            | Attribute::Custom(_) => Self::Beam,
        }
    }

    pub const ALL: [Self; 4] = [Self::Intensity, Self::Colour, Self::Position, Self::Beam];
}

/// A delay per class, in beats, before that class's fade begins.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
// r[impl cues.delay]
pub struct ClassDelays {
    #[serde(default)]
    pub intensity: f32,
    #[serde(default)]
    pub colour: f32,
    #[serde(default)]
    pub position: f32,
    #[serde(default)]
    pub beam: f32,
}

impl ClassDelays {
    #[must_use]
    pub const fn get(&self, class: AttrClass) -> f32 {
        match class {
            AttrClass::Intensity => self.intensity,
            AttrClass::Colour => self.colour,
            AttrClass::Position => self.position,
            AttrClass::Beam => self.beam,
        }
    }
}

/// Per-class fades in **beats**; `None` falls back to the cue's
/// `fade_secs`. `dimmer_out` covers an intensity that is going *down*
/// (or out), `dimmer_in` one coming up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
// r[impl cues.timing.per-attribute]
pub struct CueTiming {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dimmer_in: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dimmer_out: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beam: Option<f32>,
    #[serde(default)]
    pub delay: ClassDelays,
    /// The shape of each class's fade — linear, slow, fast, s-curve,
    /// swing — reusing the step ease. Linear unless said otherwise.
    // r[impl cues.transition-curve]
    #[serde(default, skip_serializing_if = "ClassEase::is_default")]
    pub ease: ClassEase,
}

/// An ease per class. A mover that swings into place reads as designed;
/// a straight line reads as generated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
// r[impl cues.transition-curve]
pub struct ClassEase {
    #[serde(default)]
    pub intensity: Ease,
    #[serde(default)]
    pub colour: Ease,
    #[serde(default)]
    pub position: Ease,
    #[serde(default)]
    pub beam: Ease,
}

impl ClassEase {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    #[must_use]
    pub const fn get(&self, class: AttrClass) -> Ease {
        match class {
            AttrClass::Intensity => self.intensity,
            AttrClass::Colour => self.colour,
            AttrClass::Position => self.position,
            AttrClass::Beam => self.beam,
        }
    }

    /// The same ease on every class.
    #[must_use]
    pub const fn all(ease: Ease) -> Self {
        Self {
            intensity: ease,
            colour: ease,
            position: ease,
            beam: ease,
        }
    }
}

/// The named curves a fade is written with, as sugar over `Ease`.
///
/// `Ease` cannot overshoot — its output is clamped to the move — so
/// `Swing` is the pendulum *arrival*: it leaves softly and lands at
/// twice the linear slope, which is what a mover swinging into its
/// mark looks like from the floor. `SCurve` is exactly `Sine`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
// r[impl cues.transition-curve] - the named forms
pub enum CurveName {
    #[default]
    Linear,
    /// Soft departure, linear arrival.
    Slow,
    /// Hard departure, linear arrival.
    Fast,
    /// Soft both ends — `Ease::Sine`.
    SCurve,
    /// Soft departure, hard arrival.
    Swing,
}

impl CurveName {
    #[must_use]
    pub const fn ease(self) -> Ease {
        match self {
            Self::Linear => Ease::Linear,
            Self::Slow => Ease::Curve { accel: -1.0, decel: 0.0 },
            Self::Fast => Ease::Curve { accel: 1.0, decel: 0.0 },
            Self::SCurve => Ease::Sine,
            Self::Swing => Ease::Curve { accel: -1.0, decel: 1.0 },
        }
    }
}

impl From<CurveName> for Ease {
    fn from(name: CurveName) -> Self {
        name.ease()
    }
}

/// Timing for a selection within a cue, looked up before the class
/// timing for every fixture it resolves to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
// r[impl cues.timing-overrides]
pub struct TimingOverride {
    pub selection: patch::Selection,
    pub timing: CueTiming,
}

impl CueTiming {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub const fn fade_beats(&self, class: AttrClass) -> Option<f32> {
        match class {
            AttrClass::Intensity => self.dimmer_in,
            AttrClass::Colour => self.color,
            AttrClass::Position => self.position,
            AttrClass::Beam => self.beam,
        }
    }
}

/// When a dark fixture is moved to where the coming cue wants it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
// r[impl cues.mib.mode]
pub enum MibMode {
    /// As soon as the previous cue is taken.
    Early,
    /// With the next take *after* the fixture goes dark — the cue that
    /// darkens it never moves it; the one after does.
    // r[impl cues.mib.preference] - upon-go beside early and late
    UponGo,
    /// Timed to arrive just before this cue, when both cues carry a
    /// position; otherwise the same as `Early`.
    #[default]
    Late,
    None,
}

/// Whether a running effect keeps running on a fixture while it is dark
/// and being pre-positioned.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
// r[impl cues.mib.multistep]
pub enum MultiStep {
    /// The effect keeps its phase with the rest of the rig.
    #[default]
    Running,
    /// The effect is frozen where it was when the fixture went dark, and
    /// resumes when it comes up.
    Paused,
}

/// Move-in-black settings on the cue whose fixtures come up from dark.
///
/// `mode`, `fade_beats`, `delay_beats`, `multistep` are read from the
/// cue the fixture comes up *in*; `preference` and `hold` describe the
/// cue as a dark window — how good a moment it is to move through, and
/// whether its dark fixtures must stay where they are.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
// r[impl cues.mib.mode]
// r[impl cues.mib.timing]
pub struct Mib {
    #[serde(default)]
    pub mode: MibMode,
    /// The pre-position's own fade, in beats.
    #[serde(default = "one_beat")]
    pub fade_beats: f32,
    /// Beats after the previous cue's take before the move starts.
    #[serde(default)]
    pub delay_beats: f32,
    /// How good a moment this cue is to pre-position *into* (0–100).
    /// Among the cues a fixture is dark through, the best-rated one is
    /// where the move happens.
    // r[impl cues.mib.preference]
    #[serde(default = "fifty")]
    pub preference: u8,
    /// The fixtures dark after this cue stay where they are — a light
    /// that must not move while dark, for a reveal.
    // r[impl cues.mib.hold]
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub hold: bool,
    /// Whether an effect on a fixture being pre-positioned keeps running.
    // r[impl cues.mib.multistep]
    #[serde(default)]
    pub multistep: MultiStep,
}

pub(crate) const fn one_beat() -> f32 {
    1.0
}

pub(crate) const fn fifty() -> u8 {
    50
}

impl Default for Mib {
    fn default() -> Self {
        Self {
            mode: MibMode::Late,
            fade_beats: 1.0,
            delay_beats: 0.0,
            preference: 50,
            hold: false,
            multistep: MultiStep::Running,
        }
    }
}

impl Mib {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// What takes a cue.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
// r[impl cues.trig]
pub enum Trig {
    /// The operator.
    #[default]
    Go,
    /// The clock, at a position — the same as `at`.
    At(Bars),
    /// `beats` after the previous cue was taken, on wall time at the
    /// Song tempo, with no transport needed. Follows chain.
    Follow { beats: f32 },
    /// A sound event on a named band, which the host reports by
    /// calling `go` when `pending_sound_trig` names the band it heard.
    Sound { band: String },
}

impl Trig {
    pub const fn is_go(&self) -> bool {
        matches!(self, Self::Go)
    }
}

/// How a step moves toward its own values during its transition.
///
/// This is MA3's Accel/Decel in its "Proportional" mode, and it is what
/// lets a two-step recipe be a *sine* rather than a triangle — which in
/// turn is why `Waveform` can be sugar over steps instead of a parallel
/// engine.
///
/// `Curve` is the general form: `accel` shapes how the move *leaves* the
/// previous value and `decel` how it *arrives* at this one, each −1…+1
/// (MA3's −100…+200 normalised). Negative is softer than linear — the
/// slope at that end goes to zero at −1 — and positive is harder, twice
/// the linear slope at +1. `Linear` and `Sine` are kept as the two
/// spellings everyone reaches for; `Sine` is exactly `Curve` at −1/−1.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
// r[impl effects.step.ease]
// r[impl effects.step.accel-decel]
pub enum Ease {
    #[default]
    Linear,
    /// Eases in and out — a full cycle of two `Sine` steps at
    /// `transition: 1.0` is a sine wave. Sugar for `Curve { -1, -1 }`.
    Sine,
    /// `accel` bends the departure, `decel` the arrival; positive is
    /// harder, negative softer. "Hit hard, fall soft" is `+1 / −1`.
    Curve { accel: f32, decel: f32 },
}

impl Ease {
    /// The general form of this ease, so the two named ones are visibly
    /// sugar rather than a second code path. (Shaping a transition by it,
    /// which needs `cos`, is `light_show::step::EaseCurve`.)
    // r[impl effects.step.accel-decel] - Linear and Sine remain expressible as sugar
    #[must_use]
    pub const fn as_curve(self) -> (f32, f32) {
        match self {
            Self::Linear => (0.0, 0.0),
            Self::Sine => (-1.0, -1.0),
            Self::Curve { accel, decel } => (accel.clamp(-1.0, 1.0), decel.clamp(-1.0, 1.0)),
        }
    }
}

/// The priority class a playback runs in. Declared in ascending order:
/// a later variant beats an earlier one on every attribute it asserts.
///
/// `Show` is the base — the generic rig look. `Look` steps over it,
/// `Movers` places the rig over both, and `Song` is the chart, which
/// sits on top because it is the most specific thing anyone wrote for
/// tonight. There is no numeric priority; the class *is* the priority,
/// per `r[playback.playbacks-have-priority]`.
// r[impl playback.playbacks-have-priority] - the class is the priority; nothing numeric
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub enum Class {
    Show,
    Look,
    Movers,
    Song,
}

/// One step of a macro. The verbs an operator's two hands would do,
/// written down.
// r[impl profile.macros]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum MacroStep {
    /// Hold a look by name.
    Look(String),
    /// Move a fader on the current page.
    Fader { index: usize, level: f32 },
    /// Fire a library effect by name at a level, on the macro layer.
    Effect { name: String, level: f32 },
    /// Flash a role. `kind` is a bump label — `bump`, `white`, `boost`,
    /// `burst` — as `bump::Kind::label` spells it.
    Flash { role: String, kind: String },
    /// Wait this many beats of the `Song` master.
    // r[impl profile.macros.beats]
    Wait { beats: f32 },
    /// Let go of everything the macro took.
    // r[impl profile.macros.release]
    Release,
    /// Every intensity to zero, protected roles aside.
    Blackout,
    /// DMX output on or off — a request the host carries out.
    Output(bool),
}

/// A named list of steps, run with timing.
// r[impl profile.macros]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Macro {
    #[serde(default)]
    pub about: String,
    #[serde(default)]
    pub steps: Vec<MacroStep>,
}
