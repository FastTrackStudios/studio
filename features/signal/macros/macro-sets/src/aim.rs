//! A macro's targets, from what each of its parameters is on now.

use parameters::{Holder, Normalized, Parameter, Taper, Unit, strip};
use signal::{MacroTarget, Middle};

use crate::Sets;
use crate::find::Found;
use crate::library::{LEVEL, Move, effect_of};

/// What of an effect says how much of it is heard, when it has one.
const MIX: &str = "mix";
/// All of it is, from here on: turning that up does nothing.
const ALL_WET: f64 = 0.95;
/// Where a level that is nothing now goes.
const SOME: [f64; 2] = [0.0, 0.3];

/// A parameter there is, and where it is.
#[derive(Debug, Clone)]
pub(crate) struct Control {
    /// With nothing said yet of how it moves.
    pub target: MacroTarget,
    pub parameter: Parameter,
    pub now: f64,
}

/// A control a macro moves, before its knob has a place.
#[derive(Debug, Clone)]
pub(crate) struct Aim {
    target: MacroTarget,
    now: f64,
    /// Where `now` is between the two ends, 0 to 1.
    pub place: f64,
}

impl Sets {
    /// Parameter `id` of `found`; [`LEVEL`]: its mix, or its track's fader
    /// when it is all wet.
    pub(crate) fn control(&self, found: &Found<'_>, id: &str) -> Option<Control> {
        if id != LEVEL {
            return self.parameter_of(found, id);
        }
        let mix = self.parameter_of(found, MIX).filter(|mix| mix.now < ALL_WET);
        let fader = || match found.on {
            Some(on) => fader(on, strip::VOLUME, found.fader?),
            None => own_strip(strip::VOLUME, found.fader?),
        };
        mix.or_else(fader)
    }

    fn parameter_of(&self, found: &Found<'_>, id: &str) -> Option<Control> {
        let (parameter, now) = if id == signal::BYPASS {
            let switch = Parameter::new(id, "Bypass", Unit::Toggle, 0.0, 1.0, 0.0);
            (switch, found.block.is_on(id)?)
        } else {
            let (_, parameter) = self.parameter(effect_of(found.block)?, id)?;
            (parameter.clone(), self.value(found.block, id)?)
        };
        Some(Control {
            target: MacroTarget {
                lane: found.layer.to_owned(),
                block: found.block.id.clone(),
                param: id.to_owned(),
                on: found.on,
                ..MacroTarget::default()
            },
            parameter,
            now,
        })
    }
}

/// Control `id` of a track inside, which is on `now`.
pub(crate) fn fader(owner: signal::Owner, id: &str, now: f64) -> Option<Control> {
    let mut control = own_strip(id, now)?;
    control.target.on = Some(owner);
    Some(control)
}

/// Control `id` of the track's own strip, which is on `now`.
pub(crate) fn own_strip(id: &str, now: f64) -> Option<Control> {
    Some(Control {
        target: MacroTarget {
            param: id.to_owned(),
            ..MacroTarget::default()
        },
        parameter: strip::describe(Holder::Master, id)?,
        now,
    })
}

impl Control {
    /// As `moved` has it, from here. `None` when that is nowhere: it is at
    /// the end of what the parameter has, or switched so already.
    pub fn moved(mut self, moved: &Move) -> Option<Aim> {
        if let Some(to) = moved.switches() {
            return (self.now != to).then(|| self.switched(to));
        }
        (self.target.bend, self.target.offset) = (moved.bend, moved.offset);
        let is_nothing = moved.param == LEVEL && self.now == 0.0;
        // A mirrored track is one all the way.
        let is_mirrored = self.target.is_strip() && moved.param == strip::WIDTH && self.now < 0.0;
        let ends = match is_mirrored {
            true => moved.ends(-self.now).map(|end| -end),
            false if is_nothing => SOME,
            false => moved.ends(self.now),
        };
        let is_even_in_ratio = !moved.times.is_empty() || matches!(self.parameter.unit, Unit::Hertz | Unit::Milliseconds | Unit::Seconds);
        self.between(ends, is_even_in_ratio)
    }

    /// From the first of `ends` at 0 to the other at 1.
    pub fn between(self, ends: [f64; 2], is_even_in_ratio: bool) -> Option<Aim> {
        let Self {
            mut target,
            parameter,
            now,
        } = self;
        let [low, high] = ends.map(|end| parameter.clamp(end));
        if (high - low).abs() <= f64::EPSILON * parameter.max.abs().max(1.0) {
            return None;
        }
        let is_even_in_ratio = is_even_in_ratio && low > 0.0 && high > 0.0;
        target.taper = if is_even_in_ratio { Taper::Logarithmic } else { Taper::Linear };
        // Its place is that of the whole way it would go, so that the knob of
        // a reverb that is nearly all wet stands in the middle too: past it
        // there is only less to go.
        let is_whole = !is_even_in_ratio || ends.iter().all(|end| *end > 0.0);
        let [from, to] = if is_whole { ends } else { [low, high] };
        let travel = Parameter::new("", "", Unit::Decibels, from.min(to), from.max(to), from).with_taper(target.taper);
        let along = travel.normalize(now).get();
        #[expect(clippy::cast_possible_truncation, reason = "what a target's ends are kept as")]
        {
            (target.min, target.max) = (low as f32, high as f32);
        }
        Some(Aim {
            target,
            now,
            place: if from <= to { along } else { 1.0 - along },
        })
    }

    /// `to` as soon as the knob is anywhere else, and as it is now where the
    /// knob stands.
    pub fn switched(mut self, to: f64) -> Aim {
        #[expect(clippy::cast_possible_truncation, reason = "what a target's ends are kept as")]
        let to = to as f32;
        (self.target.min, self.target.max, self.target.apart) = (to, to, true);
        Aim {
            target: self.target,
            now: self.now,
            place: 0.0,
        }
    }
}

impl Aim {
    /// It starts only when the knob leaves its place: until then the
    /// parameter is left as it is.
    pub fn apart(mut self) -> Self {
        self.target.apart = true;
        self
    }

    /// Whether both move the same parameter.
    pub fn is_same(&self, other: &Self) -> bool {
        self.target.moves_the_same(&other.target)
    }

    /// The target of a knob that stands at `knob`.
    pub fn at(self, knob: Normalized) -> MacroTarget {
        MacroTarget {
            middle: Some(Middle { knob, value: self.now }),
            ..self.target
        }
    }
}
