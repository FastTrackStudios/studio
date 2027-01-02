//! What a parameter is, for any processor: a built-in effect, the sampler,
//! the synth, a hosted plug-in, a track's fader. One model where old Studio
//! had three (`plugin-processors`' `ParamSpec`, `macromod`'s
//! `ParameterRange`/`Taper`/`Unit`/`ParameterValue`, `daw-proto`'s
//! `FxParameter`/`FxParamRange`, all at `6985ad98f`).
//!
//! - [`Parameter`]: a parameter's description. Its stable [`ParameterId`]
//!   (the key a preset, a snapshot and an envelope store it under), name,
//!   [`Unit`], range, default, [`Taper`] and [`Steps`], and whether it
//!   prints its own text (a hosted plug-in does).
//! - [`Normalized`]: a position from 0 to 1. What is automated, modulated,
//!   learned onto a controller and sent to a plug-in host. A **plain**
//!   value (`f64`) is the parameter's own: dB, Hz, ms, a choice's index.
//!   [`Parameter::normalize`] and [`Parameter::plain`] go between them, on
//!   the taper and snapped to the steps.
//! - [`Parameter::text`] and [`Parameter::parse`]: a plain value as a person
//!   reads it, and back. Each reads what the other prints.
//!   [`Parameter::shown`] and [`Parameter::held`] go between the same two
//!   numbers without the words: 35 (%) and 0.35, a Q of 0.71 and the 1.0 the
//!   EQ holds for it ([`Reading`]).
//! - [`Parameter::about`]: what it does, in a line, for whoever can't see the
//!   face. Written beside the list it's in ([`described`]).
//! - [`Address`]: **which** parameter, anywhere in a project: who holds it
//!   ([`Holder`]: a track's strip, a send, an item, the master, an effect
//!   slot, the project, the lighting and video systems) and its id there.
//!   What automation envelopes, control surfaces, macros and mix snapshots
//!   point at. The rules for every holder and id are a table in this
//!   crate's `README.md`; [`names`] builds the named forms.
//! - [`Catalogue`]: what is at an address (`catalogue.rs`), and
//!   [`Resolution`]: an address described, or kept with what it was last
//!   known as when nothing answers for it any more. [`strip`] describes a
//!   strip's own parameters with no catalogue.
//!
//! Hardly ever edited: everything that moves a parameter stands on it.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod automated;
mod catalogue;
mod maths;
pub mod names;

pub use self::automated::Automated;
pub use self::catalogue::{Catalogue, Resolution, Unresolved};

use alloc::{
    borrow::Cow,
    format,
    string::{String, ToString},
    vec::Vec,
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A parameter's id within what holds it: stable across versions and
/// sessions. A built-in processor names its parameters (`"gain"`,
/// `"threshold"`); a hosted plug-in numbers them (a CLAP `clap_id`, a VST3
/// `ParamID`, a JS slider's number, REAPER's parameter index). As JSON, a
/// name is a string and a number a number.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ParameterId {
    Number(u32),
    Name(String),
}

impl ParameterId {
    pub fn name(name: impl Into<String>) -> ParameterId {
        ParameterId::Name(name.into())
    }
}

impl From<u32> for ParameterId {
    fn from(number: u32) -> ParameterId {
        ParameterId::Number(number)
    }
}

impl From<&str> for ParameterId {
    fn from(name: &str) -> ParameterId {
        ParameterId::Name(name.into())
    }
}

/// The parameters every strip, send and item has, by name, and their
/// descriptions ([`strip::describe`]): a strip's values are **plain**
/// (volume a gain, pan −1 to 1), where every other holder's envelope values
/// are normalized.
pub mod strip {
    use alloc::vec::Vec;

    use crate::{Holder, Parameter, Unit};

    /// Volume as a gain, after the effects.
    pub const VOLUME: &str = "volume";
    /// Before the effects.
    pub const VOLUME_PRE_FX: &str = "volume_pre_fx";
    /// A gain multiplied onto the volume (REAPER's trim envelope,
    /// `TRIMVOLENV`): what a trim pass writes.
    pub const TRIM_VOLUME: &str = "trim_volume";
    pub const PAN: &str = "pan";
    pub const PAN_PRE_FX: &str = "pan_pre_fx";
    pub const WIDTH: &str = "width";
    pub const WIDTH_PRE_FX: &str = "width_pre_fx";
    pub const MUTE: &str = "mute";
    /// An item's pitch, in semitones.
    pub const PITCH: &str = "pitch";

    /// The largest gain a volume reaches: 4, about +12 dB.
    pub const MAX_GAIN: f64 = 4.0;

    /// The strip parameters `holder` has, by name, in the order a menu lists
    /// them; none for a holder that isn't a strip (a slot, the project, the
    /// lighting or video system).
    #[must_use]
    pub fn names(holder: Holder) -> &'static [&'static str] {
        match holder {
            Holder::Track(_) => &[VOLUME, VOLUME_PRE_FX, TRIM_VOLUME, PAN, PAN_PRE_FX, WIDTH, WIDTH_PRE_FX, MUTE],
            Holder::Send(_) => &[VOLUME, TRIM_VOLUME, PAN, MUTE],
            Holder::Master => &[VOLUME, TRIM_VOLUME, PAN, WIDTH, MUTE],
            Holder::Item(_) => &[VOLUME, PAN, MUTE, PITCH],
            Holder::Take { .. } => &[VOLUME],
            Holder::Slot(_) | Holder::Project | Holder::Lighting | Holder::Video => &[],
        }
    }

    /// The strip parameter `name` of `holder`, described; `None` when
    /// `holder` has no such strip parameter.
    #[must_use]
    pub fn describe(holder: Holder, name: &str) -> Option<Parameter> {
        if matches!(holder, Holder::Track(_) | Holder::Master)
            && let Some(phase) = name.strip_prefix("phase.")
        {
            let (phase, control) = phase.split_once('.')?;
            if !matches!(phase, "rescue" | "tone" | "polish" | "relational" | "depth" | "creative") {
                return None;
            }
            return match control {
                "on" => Some(Parameter::toggle(name, "Phase on", true)),
                "makeup" => Some(Parameter::new(name, "Phase make-up", Unit::Decibels, -24., 24., 0.)),
                _ => None,
            };
        }
        if !names(holder).contains(&name) {
            return None;
        }
        Some(match name {
            VOLUME | VOLUME_PRE_FX | TRIM_VOLUME => Parameter::new(name, title(name), Unit::Gain, 0.0, MAX_GAIN, 1.0),
            PAN | PAN_PRE_FX => Parameter::new(name, title(name), Unit::Balance, -1.0, 1.0, 0.0),
            WIDTH | WIDTH_PRE_FX => Parameter::new(name, title(name), Unit::Percent, -1.0, 1.0, 1.0),
            MUTE => Parameter::toggle(name, "Mute", false),
            PITCH => Parameter::new(name, "Pitch", Unit::Semitones, -48.0, 48.0, 0.0),
            _ => return None,
        })
    }

    /// Every strip parameter of `holder`, described.
    #[must_use]
    pub fn list(holder: Holder) -> Vec<Parameter> {
        names(holder).iter().filter_map(|name| describe(holder, name)).collect()
    }

    fn title(name: &str) -> &'static str {
        match name {
            VOLUME => "Volume",
            VOLUME_PRE_FX => "Volume (pre-FX)",
            TRIM_VOLUME => "Trim volume",
            PAN => "Pan",
            PAN_PRE_FX => "Pan (pre-FX)",
            WIDTH => "Width",
            WIDTH_PRE_FX => "Width (pre-FX)",
            _ => "",
        }
    }
}

/// Who holds a parameter: the owners the project's contracts name, by
/// their ids (`track::TrackId`, `routing::SendId`, `item::ItemId`, an
/// effect block's `effect_chains::BlockId`). Plain numbers, because this
/// crate sits under them. What each holder's parameter ids look like, and
/// what each survives, is the table in `README.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Holder {
    /// A track's strip.
    Track(u64),
    Send(u64),
    Item(u64),
    /// The master's strip.
    Master,
    /// An effect in a chain, built in or hosted.
    Slot(u64),
    /// One take of an item: the item, and the lane of its comping the take is.
    Take {
        item: u64,
        lane: u64,
    },
    /// The project itself, for what no track holds (its play rate).
    Project,
    /// The lighting control system (Ignition's control surface): one per
    /// project, its controls by name. What the names mean is the lighting
    /// plan's (#844); this crate only says it is one address like any other.
    Lighting,
    /// The video system: one per project, its parameters by name. What the
    /// names mean is the video plan's (#891).
    Video,
}

/// Which parameter, anywhere in a project.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Address {
    pub holder: Holder,
    pub parameter: ParameterId,
}

impl Address {
    pub fn new(holder: Holder, parameter: impl Into<ParameterId>) -> Address {
        Address {
            holder,
            parameter: parameter.into(),
        }
    }
}

/// A position along a parameter's range, 0 to 1. Made only through
/// [`Normalized::new`], which holds it in range (and turns NaN into 0).
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "f64", into = "f64")]
pub struct Normalized(f64);

impl Normalized {
    pub const MIN: Normalized = Normalized(0.0);
    pub const MAX: Normalized = Normalized(1.0);

    pub fn new(value: f64) -> Normalized {
        Normalized(if value.is_nan() { 0.0 } else { value.clamp(0.0, 1.0) })
    }

    pub const fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for Normalized {
    type Error = ParameterError;

    /// Refused outside 0 to 1, so a stored value never silently changes.
    fn try_from(value: f64) -> Result<Normalized, ParameterError> {
        if (0.0..=1.0).contains(&value) {
            Ok(Normalized(value))
        } else {
            Err(ParameterError::NotNormalized { value })
        }
    }
}

impl From<Normalized> for f64 {
    fn from(value: Normalized) -> f64 {
        value.0
    }
}

/// What a parameter's numbers mean, for showing and reading them; never
/// for maths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    /// A bare number, shown with this many decimals.
    Number {
        decimals: u8,
    },
    Decibels,
    /// Shown in kHz from 1 kHz up.
    Hertz,
    Seconds,
    Milliseconds,
    /// A plain value from 0 to 1, shown as 0 to 100 %.
    Percent,
    /// `4:1`.
    Ratio,
    Semitones,
    Degrees,
    Beats,
    /// A linear gain (1 is unity), shown and typed in dB: `-6.0 dB`, and
    /// `-inf dB` at 0. What a strip's volume is.
    Gain,
    /// A balance from −1 (left) to 1 (right), shown `C`, `30%L`, `30%R`.
    /// What a strip's pan is.
    Balance,
    /// One of these, by index: the plain value is the index.
    Choice(Vec<String>),
    /// Off (0) or on (1).
    Toggle,
    /// A unit only a hosted plug-in names, as it writes it after a value.
    Other(String),
}

/// How a normalized position maps onto the range: the curve a knob
/// travels, an automation lane draws and a modulation offset moves along.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Taper {
    /// Even across the range: gain in dB, a mix, a pan.
    #[default]
    Linear,
    /// Even in ratio: frequency and time. Needs both ends positive; a range
    /// touching zero is linear instead (macromod's rule: never an infinity).
    Logarithmic,
    /// `normalized = proportion ^ factor` (nice-plug's `skew_factor`:
    /// `0.25` and `0.5` are the usual frequency and time knobs).
    Skewed { factor: f64 },
    /// Skewed either side of `center` (a plain value), which sits at 0.5.
    SymmetricalSkewed { factor: f64, center: f64 },
}

/// How a plain value stands to the number a person reads and types, where
/// that isn't the unit's own doing (a percent's is). What is held, saved and
/// played is always the plain value: this is only how it's said.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Reading {
    /// The same number.
    #[default]
    AsHeld,
    /// The number read is the plain value times this: the EQ holds √2 times
    /// the Q its window shows, so its Q is read times 1/√2.
    Times(f64),
    /// The plain value, 0 to 1, is a place between these two (both above 0),
    /// even in ratio: a rate knob read in Hz.
    Between { low: f64, high: f64 },
}

impl Reading {
    /// The number a person reads for `plain`.
    fn read(self, plain: f64) -> f64 {
        match self {
            Reading::AsHeld => plain,
            Reading::Times(factor) => plain * factor,
            Reading::Between { low, high } => low * maths::exp(plain * maths::ln(high / low)),
        }
    }

    /// The plain value a person means by `read`. A number with no place
    /// between two ends (zero or less) is below the lower one.
    fn plain(self, read: f64) -> f64 {
        match self {
            Reading::AsHeld => read,
            Reading::Times(factor) => read / factor,
            Reading::Between { .. } if read <= 0.0 => -1.0,
            Reading::Between { low, high } => maths::ln(read / low) / maths::ln(high / low),
        }
    }
}

/// Whether a parameter moves smoothly or in whole steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Steps {
    #[default]
    Continuous,
    /// This many positions, both ends included (a mode, a band count). A
    /// choice has one per name and a toggle two, whatever this says.
    Count(u32),
}

/// One parameter, described.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Parameter {
    pub id: ParameterId,
    pub name: String,
    pub unit: Unit,
    /// The plain value at normalized 0.
    pub min: f64,
    /// The plain value at normalized 1.
    pub max: f64,
    /// The plain value it starts at and is reset to.
    pub default: f64,
    #[serde(default)]
    pub taper: Taper,
    #[serde(default)]
    pub steps: Steps,
    /// Whether it can be automated and modulated (a plug-in may say no).
    #[serde(default = "yes")]
    pub automatable: bool,
    /// The processor prints and reads its own text for a value (a hosted
    /// plug-in): ask it, through `plugin-host`, rather than [`text`].
    ///
    /// [`text`]: Parameter::text
    #[serde(default)]
    pub own_text: bool,
    /// What it does, in one line, with what its ends or its odd values mean
    /// (`0 is off`). Empty where nobody has said: a hosted plug-in's.
    #[serde(default, skip_serializing_if = "str::is_empty")]
    pub about: Cow<'static, str>,
    /// How a plain value is read and typed.
    #[serde(default, skip_serializing_if = "Parameter::read_as_held")]
    pub reading: Reading,
}

/// `all`, each with what `about` says of its id. Parameters numbered alike are
/// described once: `gain_3` is asked for as it is, then as `gain_#`, and
/// `mod_step_2_1` as `mod_step_#_#`. One `about` doesn't know (it answers
/// nothing) keeps an empty text, which an effect's own test refuses.
#[must_use]
pub fn described(mut all: Vec<Parameter>, about: impl Fn(&str) -> &'static str) -> Vec<Parameter> {
    for parameter in &mut all {
        let ParameterId::Name(id) = &parameter.id else { continue };
        let said = match about(id) {
            "" => about(&unnumbered(id)),
            said => said,
        };
        parameter.about = Cow::Borrowed(said);
    }
    all
}

/// `id` with every number at its end written `#`: `mod_step_2_1` is
/// `mod_step_#_#`. What one line about many of a kind is found by.
#[must_use]
pub fn unnumbered(id: &str) -> String {
    let mut stem = id;
    let mut numbers = 0;
    while let Some((before, number)) = stem.rsplit_once('_')
        && !number.is_empty()
        && number.bytes().all(|digit| digit.is_ascii_digit())
    {
        stem = before;
        numbers += 1;
    }
    let mut pattern = String::from(stem);
    for _ in 0..numbers {
        pattern.push_str("_#");
    }
    pattern
}

/// The note values a synced time picks from, longest first, each plain, then
/// dotted, then a triplet: `dsp_core::time::MusicalTime::ALL` by name.
pub const NOTE_VALUES: [&str; 21] = [
    "1/1", "1/1D", "1/1T", "1/2", "1/2D", "1/2T", "1/4", "1/4D", "1/4T", "1/8", "1/8D", "1/8T", "1/16", "1/16D", "1/16T", "1/32", "1/32D",
    "1/32T", "1/64", "1/64D", "1/64T",
];

/// The level a gain of nothing is shown at, dB: that and under is silence.
pub const SILENCE_DB: f64 = -150.0;

fn yes() -> bool {
    true
}

/// Why a parameter or a value was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ParameterError {
    #[error("a parameter needs a name")]
    NoName,
    #[error("the range {min} to {max} isn't a range: both ends must be numbers")]
    NotARange { min: f64, max: f64 },
    #[error("the default {default} is outside {min} to {max}")]
    DefaultOutOfRange { default: f64, min: f64, max: f64 },
    #[error("a stepped parameter has at least two steps, not {steps}")]
    TooFewSteps { steps: u32 },
    #[error("a choice needs at least one name")]
    NoChoices,
    #[error("a skew factor is a positive number, not {factor}")]
    BadSkew { factor: f64 },
    #[error("{value} isn't between 0 and 1")]
    NotNormalized { value: f64 },
    #[error("\"{text}\" isn't a value of {name}")]
    Unreadable { name: String, text: String },
}

impl Parameter {
    /// A continuous, linear parameter.
    pub fn new(id: impl Into<ParameterId>, name: impl Into<String>, unit: Unit, min: f64, max: f64, default: f64) -> Parameter {
        Parameter {
            id: id.into(),
            name: name.into(),
            unit,
            min,
            max,
            default,
            taper: Taper::Linear,
            steps: Steps::Continuous,
            automatable: true,
            own_text: false,
            about: Cow::Borrowed(""),
            reading: Reading::AsHeld,
        }
    }

    /// A choice among `names`, starting at the first.
    pub fn choice(id: impl Into<ParameterId>, name: impl Into<String>, names: &[&str]) -> Parameter {
        let last = names.len().saturating_sub(1) as f64;
        Parameter::new(
            id,
            name,
            Unit::Choice(names.iter().map(|name| name.to_string()).collect()),
            0.0,
            last,
            0.0,
        )
    }

    /// Off or on.
    pub fn toggle(id: impl Into<ParameterId>, name: impl Into<String>, on: bool) -> Parameter {
        Parameter::new(id, name, Unit::Toggle, 0.0, 1.0, if on { 1.0 } else { 0.0 })
    }

    pub fn with_taper(self, taper: Taper) -> Parameter {
        Parameter { taper, ..self }
    }

    pub fn with_steps(self, steps: u32) -> Parameter {
        Parameter {
            steps: Steps::Count(steps),
            ..self
        }
    }

    /// With what it does, in a line.
    pub fn with_about(self, about: impl Into<Cow<'static, str>>) -> Parameter {
        Parameter {
            about: about.into(),
            ..self
        }
    }

    /// Read and typed by `reading`.
    pub fn with_reading(self, reading: Reading) -> Parameter {
        Parameter { reading, ..self }
    }

    fn read_as_held(reading: &Reading) -> bool {
        *reading == Reading::AsHeld
    }

    /// The number a person reads for `plain`, in [`unit_text`]: 35 for a
    /// percent's 0.35, decibels for a gain, the real Q of an EQ. Of a choice,
    /// its place in the list, from 0; of a toggle 0 or 1.
    ///
    /// [`unit_text`]: Parameter::unit_text
    #[must_use]
    pub fn shown(&self, plain: f64) -> f64 {
        let value = self.reading.read(plain);
        match self.unit {
            Unit::Percent | Unit::Balance => value * 100.0,
            Unit::Gain if value <= 0.0 => SILENCE_DB,
            Unit::Gain => maths::decibels(value),
            _ => value,
        }
    }

    /// The plain value a person means by the number `shown`: what
    /// [`shown`](Self::shown) makes, back. Not held in range.
    #[must_use]
    pub fn held(&self, shown: f64) -> f64 {
        let value = match self.unit {
            Unit::Percent | Unit::Balance => shown / 100.0,
            Unit::Gain if shown <= SILENCE_DB => 0.0,
            Unit::Gain => maths::gain(shown),
            _ => shown,
        };
        self.reading.plain(value)
    }

    /// What [`shown`](Self::shown)'s number is in: `dB`, `Hz`, `%`; `choice`
    /// and `switch` for those, nothing for a bare number.
    #[must_use]
    pub fn unit_text(&self) -> &str {
        match &self.unit {
            Unit::Number { .. } => "",
            Unit::Decibels | Unit::Gain => "dB",
            Unit::Hertz => "Hz",
            Unit::Seconds => "s",
            Unit::Milliseconds => "ms",
            Unit::Percent => "%",
            Unit::Ratio => ":1",
            Unit::Semitones => "st",
            Unit::Degrees => "°",
            Unit::Beats => "beats",
            Unit::Balance => "% (left below 0, right above)",
            Unit::Choice(_) => "choice",
            Unit::Toggle => "switch",
            Unit::Other(unit) => unit,
        }
    }

    /// The rule for a description: a name, a range of two numbers, the
    /// default inside it, at least two steps, a choice with a name, a
    /// positive skew.
    pub fn check(&self) -> Result<(), ParameterError> {
        if self.name.trim().is_empty() {
            return Err(ParameterError::NoName);
        }
        if !self.min.is_finite() || !self.max.is_finite() {
            return Err(ParameterError::NotARange {
                min: self.min,
                max: self.max,
            });
        }
        let (low, high) = (self.min.min(self.max), self.min.max(self.max));
        if !(low..=high).contains(&self.default) {
            return Err(ParameterError::DefaultOutOfRange {
                default: self.default,
                min: self.min,
                max: self.max,
            });
        }
        if let Steps::Count(steps @ 0..2) = self.steps {
            return Err(ParameterError::TooFewSteps { steps });
        }
        if matches!(&self.unit, Unit::Choice(names) if names.is_empty()) {
            return Err(ParameterError::NoChoices);
        }
        match self.taper {
            Taper::Skewed { factor } | Taper::SymmetricalSkewed { factor, .. } if !(factor > 0.0 && factor.is_finite()) => {
                Err(ParameterError::BadSkew { factor })
            }
            Taper::Linear | Taper::Logarithmic | Taper::Skewed { .. } | Taper::SymmetricalSkewed { .. } => Ok(()),
        }
    }

    /// How many positions it has, if it moves in steps.
    pub fn step_count(&self) -> Option<u32> {
        match (&self.unit, self.steps) {
            (Unit::Choice(names), _) => Some(names.len().max(1) as u32),
            (Unit::Toggle, _) => Some(2),
            (_, Steps::Count(steps)) => Some(steps),
            (_, Steps::Continuous) => None,
        }
    }

    /// `plain` inside the range and on a step; NaN is the default.
    pub fn clamp(&self, plain: f64) -> f64 {
        let (low, high) = (self.min.min(self.max), self.min.max(self.max));
        let value = if plain.is_nan() { self.default } else { plain.clamp(low, high) };
        match self.step_count() {
            Some(steps) if steps > 1 => {
                let span = self.max - self.min;
                if span == 0.0 {
                    return self.min;
                }
                let last = f64::from(steps - 1);
                let index = maths::round((value - self.min) / span * last);
                self.min + span * index / last
            }
            Some(_) => self.min,
            None => value,
        }
    }

    /// Where `plain` sits along the range, on the taper.
    pub fn normalize(&self, plain: f64) -> Normalized {
        let span = self.max - self.min;
        if span == 0.0 {
            return Normalized::MIN;
        }
        let value = self.clamp(plain);
        let proportion = (value - self.min) / span;
        Normalized::new(match self.taper {
            Taper::Logarithmic if self.log_usable() => {
                let (low, high) = (maths::ln(self.min), maths::ln(self.max));
                (maths::ln(value) - low) / (high - low)
            }
            Taper::Skewed { factor } => maths::powf(proportion, factor),
            Taper::SymmetricalSkewed { factor, center } => {
                let c = ((center - self.min) / span).clamp(0.0, 1.0);
                if proportion > c {
                    maths::powf((proportion - c) / (1.0 - c), factor) * 0.5 + 0.5
                } else if c > 0.0 {
                    (1.0 - maths::powf((c - proportion) / c, factor)) * 0.5
                } else {
                    0.5
                }
            }
            Taper::Linear | Taper::Logarithmic => proportion,
        })
    }

    /// The plain value at `position`, on the taper and snapped to a step.
    pub fn plain(&self, position: Normalized) -> f64 {
        let n = position.get();
        let span = self.max - self.min;
        let proportion = match self.taper {
            Taper::Logarithmic if self.log_usable() => {
                let (low, high) = (maths::ln(self.min), maths::ln(self.max));
                return self.clamp(maths::exp(low + (high - low) * n));
            }
            Taper::Skewed { factor } => maths::powf(n, 1.0 / factor),
            Taper::SymmetricalSkewed { factor, center } => {
                let c = if span == 0.0 {
                    0.0
                } else {
                    ((center - self.min) / span).clamp(0.0, 1.0)
                };
                if n > 0.5 {
                    maths::powf((n - 0.5) * 2.0, 1.0 / factor) * (1.0 - c) + c
                } else {
                    (1.0 - maths::powf((0.5 - n) * 2.0, 1.0 / factor)) * c
                }
            }
            Taper::Linear | Taper::Logarithmic => n,
        };
        self.clamp(self.min + span * proportion)
    }

    /// The default's position.
    pub fn default_position(&self) -> Normalized {
        self.normalize(self.default)
    }

    fn log_usable(&self) -> bool {
        self.min > 0.0 && self.max > 0.0
    }

    /// `plain` as a person reads it, by its unit: `-12.0 dB`, `5.50 kHz`,
    /// `250.0 ms`, `50.0 %`, `On`, a choice's name. [`parse`](Self::parse)
    /// reads it back.
    pub fn text(&self, plain: f64) -> String {
        let value = self.reading.read(self.clamp(plain));
        match &self.unit {
            Unit::Number { decimals } => format!("{value:.prec$}", prec = usize::from(*decimals)),
            Unit::Decibels => format!("{value:.1} dB"),
            Unit::Hertz if maths::round(value * 10.0) >= 10_000.0 => format!("{:.2} kHz", value / 1000.0),
            Unit::Hertz => format!("{value:.1} Hz"),
            Unit::Seconds => format!("{value:.2} s"),
            Unit::Milliseconds => format!("{value:.1} ms"),
            Unit::Percent => format!("{:.1} %", value * 100.0),
            Unit::Ratio => format!("{value:.1}:1"),
            Unit::Semitones => format!("{value:.1} st"),
            Unit::Degrees => format!("{value:.1}°"),
            Unit::Beats => format!("{value:.2} beats"),
            Unit::Gain if value <= 0.0 => String::from("-inf dB"),
            Unit::Gain => format!("{:.1} dB", maths::decibels(value)),
            Unit::Balance if maths::round(value * 100.0) == 0.0 => String::from("C"),
            Unit::Balance if value < 0.0 => format!("{:.0}%L", -value * 100.0),
            Unit::Balance => format!("{:.0}%R", value * 100.0),
            Unit::Choice(names) => names.get(maths::round(value) as usize).cloned().unwrap_or_default(),
            Unit::Toggle => String::from(if value >= 0.5 { "On" } else { "Off" }),
            Unit::Other(unit) => format!("{value:.2} {unit}"),
        }
    }

    /// The plain value `text` names: what [`text`](Self::text) prints, with
    /// or without its unit, any case. Held in range and on a step.
    pub fn parse(&self, text: &str) -> Result<f64, ParameterError> {
        self.read(text).map(|value| self.clamp(value))
    }

    /// [`parse`](Self::parse) as it was written, in range or not: for
    /// whoever would rather refuse a value than move it.
    pub fn read(&self, text: &str) -> Result<f64, ParameterError> {
        let refused = || ParameterError::Unreadable {
            name: self.name.clone(),
            text: text.into(),
        };
        let t = text.trim();
        let number = |t: &str| t.trim().parse::<f64>().ok().filter(|value| value.is_finite());
        let value = match &self.unit {
            Unit::Choice(names) => names
                .iter()
                .position(|name| name.eq_ignore_ascii_case(t))
                .map(|index| index as f64)
                .or_else(|| number(t)),
            Unit::Toggle => match t.to_ascii_lowercase().as_str() {
                "on" | "1" | "true" => Some(1.0),
                "off" | "0" | "false" => Some(0.0),
                _ => None,
            },
            Unit::Hertz => match strip_suffix(t, "khz") {
                Some(kilo) => number(kilo).map(|value| value * 1000.0),
                None => number(strip_suffix(t, "hz").unwrap_or(t)),
            },
            Unit::Percent => number(t.trim_end_matches('%')).map(|value| value / 100.0),
            Unit::Ratio => number(strip_suffix(t, ":1").unwrap_or(t)),
            Unit::Degrees => number(t.trim_end_matches('°')),
            Unit::Decibels => number(strip_suffix(t, "db").unwrap_or(t)),
            Unit::Seconds => number(strip_suffix(t, "s").unwrap_or(t)),
            Unit::Milliseconds => number(strip_suffix(t, "ms").unwrap_or(t)),
            Unit::Semitones => number(strip_suffix(t, "st").unwrap_or(t)),
            Unit::Beats => number(strip_suffix(t, "beats").unwrap_or(t)),
            Unit::Gain => {
                let decibels = strip_suffix(t, "db").unwrap_or(t).trim();
                if decibels.eq_ignore_ascii_case("-inf") {
                    Some(0.0)
                } else {
                    number(decibels).map(maths::gain)
                }
            }
            Unit::Balance => balance(t),
            Unit::Other(unit) => number(strip_suffix(t, unit).unwrap_or(t)),
            Unit::Number { .. } => number(t),
        };
        value.map(|value| self.reading.plain(value)).ok_or_else(refused)
    }
}

/// A balance as [`Unit::Balance`] prints it (`C`, `30%L`, `30R`, `L30`),
/// or a plain number from −1 to 1.
fn balance(text: &str) -> Option<f64> {
    let t = text.trim();
    if t.eq_ignore_ascii_case("c") || t.eq_ignore_ascii_case("center") || t.eq_ignore_ascii_case("centre") {
        return Some(0.0);
    }
    let side = |t: &str| -> Option<f64> { t.trim().trim_end_matches('%').trim().parse::<f64>().ok().filter(|v| v.is_finite()) };
    if let Some(rest) = strip_suffix(t, "l").or_else(|| t.get(1..).filter(|_| t.starts_with(['L', 'l']))) {
        return side(rest).map(|percent| -percent / 100.0);
    }
    if let Some(rest) = strip_suffix(t, "r").or_else(|| t.get(1..).filter(|_| t.starts_with(['R', 'r']))) {
        return side(rest).map(|percent| percent / 100.0);
    }
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// `text` without `suffix` at its end (any case), if it ends with it.
fn strip_suffix<'a>(text: &'a str, suffix: &str) -> Option<&'a str> {
    let at = text.len().checked_sub(suffix.len())?;
    let (head, tail) = (text.get(..at)?, text.get(at..)?);
    tail.eq_ignore_ascii_case(suffix).then_some(head)
}

#[cfg(test)]
mod tests;

#[test]
fn phase_controls_are_available_by_address_only() {
    for holder in [Holder::Track(1), Holder::Master] {
        assert_eq!(strip::describe(holder, "phase.tone.on").unwrap().default, 1.);
        let trim = strip::describe(holder, "phase.relational.makeup").unwrap();
        assert_eq!((trim.min, trim.max, trim.default), (-24., 24., 0.));
        assert!(!strip::names(holder).contains(&"phase.tone.on"));
        assert!(strip::describe(holder, "phase.unknown.on").is_none());
    }
    assert!(strip::describe(Holder::Slot(1), "phase.tone.on").is_none());
}
