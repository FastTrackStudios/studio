//! A chain's macros: knobs that move several parameters together.
//!
//! A target moves its parameter one of three ways:
//!
//! - **Through its middle** ([`MacroTarget::middle`]): from `min` at 0,
//!   through where a person left the parameter, to `max` at 1. The values
//!   are written where the parameter is kept (a block's own `params`, a
//!   strip's fader), so nothing has to run for it, and making one changes
//!   no sound: the knob starts at its middle, which is what plays now.
//!   Someone who then sets the parameter by hand has moved the middle: the
//!   next turn finds the parameter somewhere else than the knob left it and
//!   goes on from there ([`MacroTarget::settled`]), without a jump.
//! - **Along a line** ([`MacroMode::Set`] with no middle): `min` to `max`,
//!   whatever the parameter was (a rig's own macros, as they always were).
//! - **On top** ([`MacroMode::Modulate`]): an offset, the value kept.
//!
//! A target names a block of its own chain, or, with [`MacroTarget::on`], one
//! of another's (a folder's Punch is the compressors on the tracks in it).
//! With no block it is a strip's own control, by its name in
//! [`parameters::strip`]: its width. Those outside the chain are written by
//! whoever holds both ([`Chain::turned`] says to what). Of a block it may name
//! its switch, too ([`BYPASS`]).
//!
//! `Macro`, `MacroTarget` and `MacroMode` moved here from `chain.rs`; what
//! was added is left out when it holds its default, so a chain written
//! before reads and writes the same.

use alloc::string::String;
use alloc::vec::Vec;

use parameters::{Normalized, Parameter, Taper, Unit};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::action::SignalError;
use crate::block::Block;
use crate::chain::{Chain, Layer, Phase};
use crate::preset::Owner;

/// A macro knob: one of the chain's macro parameters, driving block
/// parameters by id (never a block's internals), so it works the same on
/// a compiled-in block and on its CLAP.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Macro {
    pub name: String,
    pub targets: Vec<MacroTarget>,
    /// Where the knob is, 0 to 1. A target in [`MacroMode::Set`] follows it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub value: Normalized,
    /// Where it goes back to (a double tap): where it was when it was made.
    /// `None`: see [`Macro::rest`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rest: Option<Normalized>,
    /// How its place is read out ([`reading`]). Empty: as more or less than at
    /// rest. A word this app doesn't know: as a level.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reads: String,
    /// The mix phase it belongs to: its group on the macro page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<Phase>,
    /// What it does to the sound, in one word ([`family`]): its colour.
    /// Empty, or a word this app doesn't know: its effect's own.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub family: String,
    /// What it was made from in a starting set (`punch`, `region:Weight`):
    /// under another name it is still that one, and isn't offered again.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub origin: String,
    /// The block whose picture shows what it does, by its id (of this chain,
    /// or of the chain its targets are on). `None`: the first it moves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shows: Option<String>,
}

fn is_zero(value: &Normalized) -> bool {
    value.get() == 0.0
}

/// What a target calls its block's switch, [`Block::bypass`]: 1 is bypassed.
pub const BYPASS: &str = "bypass";

impl Block {
    /// What a macro's target `param` is on here: what is written for it, or
    /// the block's switch. `None`: nothing is, it's on its default.
    #[must_use]
    pub fn is_on(&self, param: &str) -> Option<f64> {
        if param == BYPASS {
            return Some(f64::from(u8::from(self.bypass)));
        }
        self.params.get(param).copied()
    }
}

/// The words [`Macro::family`] knows.
pub mod family {
    /// How loud.
    pub const LEVEL: &str = "level";
    /// Gate, compressor, transients.
    pub const DYNAMICS: &str = "dynamics";
    /// An EQ's low end: body, weight.
    pub const LOW: &str = "low";
    /// An EQ's high end: crack, air.
    pub const HIGH: &str = "high";
    /// Saturation, amps.
    pub const DRIVE: &str = "drive";
    /// Reverb and rooms.
    pub const SPACE: &str = "space";
    /// Delay.
    pub const ECHO: &str = "echo";
    /// Chorus and its kin, width.
    pub const MOTION: &str = "motion";
    /// Every one of them, in a chain's usual order.
    pub const ALL: [&str; 8] = [DYNAMICS, LOW, HIGH, DRIVE, MOTION, ECHO, SPACE, LEVEL];
}

/// The words [`Macro::reads`] knows: how a knob's place is read out, and
/// where its fill starts.
pub mod reading {
    /// 0 to 100 %, and 0 is off.
    pub const LEVEL: &str = "level";
    /// 0 to 200 %, its normal level in the middle.
    pub const WET: &str = "wet";
    /// More or less than at rest.
    pub const RELATIVE: &str = "relative";
    /// The first parameter it moves, in its own unit (an EQ band's gain).
    pub const VALUE: &str = "value";
    pub const ALL: [&str; 4] = [LEVEL, WET, RELATIVE, VALUE];
}

impl Macro {
    /// Where the knob goes back to: where it was made, else where its first
    /// target was last set by hand, else the half.
    #[must_use]
    pub fn rest(&self) -> Normalized {
        let middle = || self.targets.iter().find_map(|target| target.middle).map(|middle| middle.knob);
        self.rest.or_else(middle).unwrap_or(Normalized::new(0.5))
    }

    /// The block it shows under its new number, where `new` has one.
    pub fn renumber(&mut self, new: impl Fn(&str) -> Option<String>) {
        if let Some(id) = self.shows.as_deref().and_then(new) {
            self.shows = Some(id);
        }
    }
}

/// Which macros a chain is offered beside its own: a starting set follows
/// from what its track is, and offers what the chain doesn't have yet.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MacroSet {
    /// The set chosen by hand. `None`: the one the track's name says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// What isn't offered any more, by its [`Macro::origin`]: taken out by
    /// hand.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub without: Vec<String>,
}

impl MacroSet {
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// One parameter a macro moves.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MacroTarget {
    /// The layer, by name (empty for a strip's own control).
    pub lane: String,
    /// The block, by id (empty: the strip's own control `param`).
    pub block: String,
    /// The parameter, by id.
    pub param: String,
    #[serde(default)]
    pub mode: MacroMode,
    /// `Set`: the plain value at macro 0 and at macro 1 (either way
    /// round). `Modulate`: the normalized offset at macro 0 and at 1.
    pub min: f32,
    pub max: f32,
    /// Whose it is, when it isn't this chain's own: another track's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<Owner>,
    /// Where a person left the parameter, and where the knob was then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub middle: Option<Middle>,
    /// How the value travels between the ends and the middle: evenly, or
    /// evenly in ratio (a frequency, a time, a fader's gain).
    #[serde(default, skip_serializing_if = "is_linear")]
    pub taper: Taper,
    /// At its middle it is apart: the parameter is left as it was there (an
    /// EQ band that is off), and anywhere else it runs from `min` to `max` as
    /// if there were no middle. With both the same it is switched: the band
    /// comes on, at its frequency, with the first turn.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub apart: bool,
    /// Both ends may be on the same side of the middle: it goes from `min`
    /// through the middle to `max` whatever they are (a dip that is deepest
    /// where the knob is). Otherwise the ends hold the middle between them.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub bend: bool,
    /// It adds how far it has come from its middle to whatever the parameter
    /// is on, and never sets it: several macros can share a make-up, turned in
    /// any order.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub offset: bool,
}

fn is_linear(taper: &Taper) -> bool {
    *taper == Taper::Linear
}

/// Where a macro passes through the value a person set.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Middle {
    /// Where the knob was, 0 to 1.
    pub knob: Normalized,
    /// The parameter's plain value there.
    pub value: f64,
}

/// How a macro drives its parameter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum MacroMode {
    /// It sets the parameter's value.
    #[default]
    Set,
    /// It offsets the parameter's own value, which is kept
    /// (`CLAP_EVENT_PARAM_MOD` on a CLAP backend).
    Modulate,
}

/// How far a parameter may be from where a knob left it and still be there,
/// as a share of the sweep: more than a value loses on its way through a
/// 32-bit float, far less than anyone can turn or hear.
const SAME: f64 = 1e-5;

impl MacroTarget {
    /// The value a `Set` target takes with the knob at `value`: along its
    /// range, linearly.
    #[must_use]
    pub fn at(&self, value: Normalized) -> f32 {
        #[allow(clippy::cast_possible_truncation)]
        let k = value.get() as f32;
        self.min + (self.max - self.min) * k
    }

    /// Whether what it does is written in the parameter's own value, so
    /// that a chain plays the same whether or not anything knows its macros.
    #[must_use]
    pub fn is_in_the_value(&self) -> bool {
        self.mode == MacroMode::Set && (self.middle.is_some() || self.is_outside())
    }

    /// Whether it moves something the chain doesn't hold: another's, or a
    /// strip's own control.
    #[must_use]
    pub fn is_outside(&self) -> bool {
        self.on.is_some() || self.is_strip()
    }

    /// Whether both move the same parameter.
    #[must_use]
    pub fn moves_the_same(&self, other: &Self) -> bool {
        (self.on, &self.lane, &self.block, &self.param) == (other.on, &other.lane, &other.block, &other.param)
    }

    /// Whether it is a strip's own control (its fader, its pan).
    #[must_use]
    pub fn is_strip(&self) -> bool {
        self.block.is_empty()
    }

    /// The plain value with the knob at `knob`. Through the middle where
    /// there is one: exactly the middle's value at the middle, `min` at 0 and
    /// `max` at 1, never turning back on the way. A value set past an end by
    /// hand is that end until it's set again.
    #[must_use]
    pub fn value_at(&self, knob: Normalized) -> f64 {
        let Some(Middle { knob: at, value }) = self.middle else {
            return f64::from(self.at(knob));
        };
        if knob == at {
            return value;
        }
        if self.apart {
            return between(self.taper, f64::from(self.min), f64::from(self.max), knob.get());
        }
        let (low, high) = self.ends(value);
        let (from, to, share) = if knob < at {
            (low, value, knob.get() / at.get())
        } else {
            (value, high, (knob.get() - at.get()) / (1.0 - at.get()))
        };
        between(self.taper, from, to, share)
    }

    /// The values at 0 and at 1, widened to hold `value` unless it bends.
    fn ends(&self, value: f64) -> (f64, f64) {
        let (min, max) = (f64::from(self.min), f64::from(self.max));
        if self.bend {
            (min, max)
        } else if min <= max {
            (min.min(value), max.max(value))
        } else {
            (min.max(value), max.min(value))
        }
    }

    /// What the knob going from `was` to `knob` sets the parameter to, which
    /// is `now` (`None`: on the default its middle was taken at, or where the
    /// knob left it).
    fn turn(&mut self, was: Normalized, knob: Normalized, now: Option<f64>) -> f64 {
        let Some(now) = now else { return self.value_at(knob) };
        if self.offset {
            let (from, to) = (self.value_at(was), self.value_at(knob));
            // Where nobody else has moved it, it's this one's alone.
            return if self.is_near(from, now) { to } else { now + (to - from) };
        }
        *self = self.clone().settled(was, now);
        self.value_at(knob)
    }

    /// Whether the parameter, now at `now`, is still where the knob `left` it.
    fn is_near(&self, left: f64, now: f64) -> bool {
        let (low, high) = self.ends(left);
        (now - left).abs() <= SAME * (high - low).abs().max(left.abs()).max(f64::MIN_POSITIVE)
    }

    /// Whether it has one value anywhere but at its middle.
    fn is_switched(&self) -> bool {
        self.apart && self.min.to_bits() == self.max.to_bits()
    }

    /// Whether with the knob at `knob` what it switches on is off yet.
    #[must_use]
    pub fn is_waiting(&self, knob: Normalized) -> bool {
        self.is_a_switch() && !self.is_near(f64::from(self.min), self.value_at(knob))
    }

    /// Whether what it switches is itself a switch: a whole effect's, or a
    /// band's.
    fn is_a_switch(&self) -> bool {
        self.is_switched() && (self.param == BYPASS || self.param.starts_with("on_"))
    }

    /// Whether it moves something of what `switch` switches: of its effect,
    /// or of its band (`gain_3` of `on_3`).
    fn is_behind(&self, switch: &Self) -> bool {
        let band = switch.param.strip_prefix("on_");
        (self.on, &self.block) == (switch.on, &switch.block)
            && band.is_none_or(|band| self.param.rsplit_once('_').is_some_and(|(_, of)| of == band))
    }

    /// This target with its middle where the parameter is `now`, if someone
    /// has moved it since the knob, at `knob`, last set it. One with no
    /// middle has none to move. One switched keeps what it was switched to by
    /// hand (a band's frequency); switched back, it comes on again.
    #[must_use]
    pub fn settled(mut self, knob: Normalized, now: f64) -> Self {
        let Some(middle) = self.middle else { return self };
        if self.is_near(self.value_at(knob), now) {
            return self;
        }
        if self.is_switched() {
            let is_other = (now - middle.value).abs() > SAME * now.abs();
            if is_other && !self.is_a_switch() {
                #[allow(clippy::cast_possible_truncation)]
                let now = now as f32;
                (self.min, self.max) = (now, now);
            }
            // Set where the knob is at rest it is so there, too.
            if knob == middle.knob {
                self.middle = Some(Middle { knob, value: now });
            }
        } else {
            self.apart = false;
            self.middle = Some(Middle { knob, value: now });
        }
        self
    }
}

/// `share` of the way from `from` to `to`, on `taper`.
fn between(taper: Taper, from: f64, to: f64, share: f64) -> f64 {
    let (min, max) = (from.min(to), from.max(to));
    let travel = Parameter::new("", "", Unit::Decibels, min, max, min).with_taper(taper);
    let share = if from <= to { share } else { 1.0 - share };
    travel.plain(Normalized::new(share))
}

/// What turning a macro comes to.
#[derive(Clone, Debug, PartialEq)]
pub struct Turned {
    /// The chain with the knob there, and its own blocks set.
    pub chain: Chain,
    /// What was set in it, each with the layer it is in, and to what (plain
    /// values).
    pub inside: Vec<(MacroTarget, f64)>,
    /// What to set outside the chain, and to what (plain values).
    pub outside: Vec<(MacroTarget, f64)>,
}

impl Macro {
    /// Takes over what was done by hand to what it switches on, before it is
    /// turned. `now`: what a target is on, if anything says.
    ///
    /// - Switched on while the knob is at rest, an effect or a band sounds as
    ///   it is there: the rest goes on from that, and doesn't start over.
    /// - Set while the knob is elsewhere, it has a sound at the knob's old
    ///   place too, so it stays on there.
    fn takes_over(&mut self, now: impl Fn(&MacroTarget) -> Option<f64>) {
        let was = self.value;
        let switches: Vec<MacroTarget> = self.targets.iter().filter(|target| target.is_a_switch()).cloned().collect();
        for switch in switches {
            let Some(middle) = switch.middle else { continue };
            if middle.knob == was {
                let is_on = |now: f64| !switch.is_near(middle.value, now) && switch.is_near(f64::from(switch.min), now);
                if !now(&switch).is_some_and(is_on) {
                    continue;
                }
                let behind = |target: &&mut MacroTarget| target.is_behind(&switch) && !target.is_a_switch() && !target.offset;
                for target in self.targets.iter_mut().filter(behind) {
                    let Some(Middle { value, .. }) = target.middle else { continue };
                    let here = now(target).unwrap_or(value);
                    if target.is_switched() {
                        #[allow(clippy::cast_possible_truncation)]
                        let end = here as f32;
                        (target.min, target.max) = (end, end);
                    } else {
                        target.apart = false;
                    }
                    target.middle = Some(Middle { knob: was, value: here });
                }
                continue;
            }
            // At an end there is nothing of it: it may be off there.
            if middle.knob.get() <= 0.0 || middle.knob.get() >= 1.0 {
                continue;
            }
            let is_set = |target: &MacroTarget| {
                target.apart && !target.is_switched() && now(target).is_some_and(|now| !target.is_near(target.value_at(was), now))
            };
            let is_taken = self.targets.iter().any(|target| target.is_behind(&switch) && is_set(target));
            if is_taken {
                for target in self
                    .targets
                    .iter_mut()
                    .filter(|target| target.is_behind(&switch) && target.is_switched())
                {
                    target.middle = Some(Middle {
                        knob: middle.knob,
                        value: f64::from(target.min),
                    });
                }
            }
        }
    }
}

impl Chain {
    /// This chain with macro `name` turned to `value`: each target it sets
    /// follows, from where its parameter is now. `now` reads what a target
    /// outside the chain is on. One that isn't there any more, here (in any
    /// layer) or there (`None`), is left alone.
    ///
    /// # Errors
    /// [`SignalError::NoSuchMacro`].
    pub fn turned(&self, name: &str, value: Normalized, now: impl Fn(&MacroTarget) -> Option<f64>) -> Result<Turned, SignalError> {
        let mut chain = self.clone();
        let at = chain
            .macros
            .iter()
            .position(|m| m.name == name)
            .ok_or_else(|| SignalError::NoSuchMacro { name: name.into() })?;
        let mut knob = chain.macros[at].clone();
        knob.takes_over(|target| {
            if target.is_outside() {
                return now(target);
            }
            let mut blocks = chain.lanes.iter().flat_map(|layer| &layer.blocks);
            blocks.find(|block| block.id == target.block)?.is_on(&target.param)
        });
        let was = core::mem::replace(&mut knob.value, value);
        let (mut inside, mut outside) = (Vec::new(), Vec::new());
        for target in knob.targets.iter_mut().filter(|target| target.mode == MacroMode::Set) {
            if target.is_outside() {
                if let Some(now) = now(target) {
                    let to = target.turn(was, value, Some(now));
                    outside.push((target.clone(), to));
                }
                continue;
            }
            let Some((layer, block)) = chain.moved_block(target) else {
                continue;
            };
            target.lane = layer;
            let to = target.turn(was, value, block.is_on(&target.param));
            if target.param == BYPASS {
                block.bypass = to >= 0.5;
            } else {
                block.params.insert(target.param.clone(), to);
            }
            inside.push((target.clone(), to));
        }
        chain.macros[at] = knob;
        Ok(Turned { chain, inside, outside })
    }

    /// The block `target` moves and its layer: in the one it names, else
    /// wherever it has gone.
    fn moved_block(&mut self, target: &MacroTarget) -> Option<(String, &mut Block)> {
        let has = |layer: &Layer| layer.blocks.iter().any(|block| block.id == target.block);
        let named = self.lanes.iter().position(|layer| layer.name == target.lane && has(layer));
        let at = named.or_else(|| self.lanes.iter().position(has))?;
        let layer = &mut self.lanes[at];
        let block = layer.blocks.iter_mut().find(|block| block.id == target.block)?;
        Some((layer.name.clone(), block))
    }

    /// `keep` over every target that moves something outside the chain, which
    /// it may point elsewhere; one it answers `false` to goes, and so does a
    /// macro left with none by it.
    pub fn retarget_outside(&mut self, mut keep: impl FnMut(&mut MacroTarget) -> bool) {
        self.macros.retain_mut(|knob| {
            let had = knob.targets.len();
            knob.targets.retain_mut(|target| !target.is_outside() || keep(target));
            knob.targets.len() == had || !knob.targets.is_empty()
        });
    }

    /// This chain, copied along with others, moving the copies: each block a
    /// macro names, here or on another track, under the number `block` gives
    /// it, each owner as `owner` says. What either has no answer for wasn't
    /// copied and stays as it is. (A block's number is one effect's in the
    /// whole project.)
    pub fn follow_copies(&mut self, block: impl Fn(&str) -> Option<String>, owner: impl Fn(Owner) -> Option<Owner>) {
        for knob in &mut self.macros {
            knob.renumber(&block);
            for target in &mut knob.targets {
                if let Some(id) = block(&target.block) {
                    target.block = id;
                }
                target.on = target.on.map(|on| owner(on).unwrap_or(on));
            }
        }
    }

    /// Whether every macro only sets values that are kept where they are set
    /// ([`MacroTarget::is_in_the_value`]): the chain then runs as it would
    /// with none.
    #[must_use]
    pub fn macros_are_in_the_values(&self) -> bool {
        self.macros.iter().flat_map(|knob| &knob.targets).all(MacroTarget::is_in_the_value)
    }

    /// This chain with only the macros something has to run for.
    #[must_use]
    pub fn with_running_macros(mut self) -> Self {
        self.macros.retain_mut(|knob| {
            let had = knob.targets.len();
            knob.targets.retain(|target| !target.is_in_the_value());
            had == 0 || !knob.targets.is_empty()
        });
        self.macro_set = MacroSet::default();
        self
    }
}
