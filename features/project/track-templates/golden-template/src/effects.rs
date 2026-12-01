//! Old Studio's plug-ins as the rewrite's effects: the explicit table.
//!
//! The golden template names its effects and their settings in old
//! Studio's words: `FTS Reverb`, `"Decay Div" "1/4"`. Each plug-in maps to
//! an effect id the engine makes (`apps/studio-engine/src/effects.rs`) and
//! its contract's parameter list (`reverb::parameters()`…), whose position
//! is a slot's parameter index. A setting maps by its name, the same in
//! both nearly everywhere (both were written from the same plug-ins);
//! where the name or the value's words differ, [`RENAMED`] and
//! [`convert`] say how. What the rewrite has no parameter for is in
//! [`NOT_IN_THE_REWRITE`], with why: the effect is still added, with
//! everything else set, and the setting is reported, never silently lost.
//! A plug-in with no effect at all is marked `unavailable` in the file, with
//! why: [`map`] gives [`Unmapped::Unavailable`] for it, and whoever prepares
//! reports it.

use fx_chain::{EffectId, ParamValue, Slot, SlotId};
use parameters::{Parameter, Unit};

use crate::file::Fx;

/// One plug-in: its old name, the rewrite's effect id, and its parameters.
pub struct Mapping {
    pub old: &'static str,
    pub id: &'static str,
    pub parameters: fn() -> Vec<Parameter>,
}

fn none() -> Vec<Parameter> {
    Vec::new()
}

/// Every plug-in the golden template sets up (`mix_chains.rs`), and the
/// rewrite's effect for it.
pub const TABLE: &[Mapping] = &[
    Mapping {
        old: "FTS EQ",
        id: "fts:eq",
        parameters: eq::parameters,
    },
    Mapping {
        old: "FTS Comp",
        id: "fts:comp",
        parameters: comp::parameters,
    },
    Mapping {
        old: "FTS Gate",
        id: "fts:gate",
        parameters: gate::parameters,
    },
    Mapping {
        old: "FTS Saturate",
        id: "fts:saturation",
        parameters: saturation::parameters,
    },
    Mapping {
        old: "FTS Reverb",
        id: "fts:reverb",
        parameters: reverb::parameters,
    },
    Mapping {
        old: "FTS Delay",
        id: "fts:delay",
        parameters: delay::parameters,
    },
    Mapping {
        old: "FTS Pitch",
        id: "fts:pitch",
        parameters: pitch::parameters,
    },
    // Old Studio's dual-capsule mic, set up with nothing set: the rewrite's
    // mic modeling, which plays once its models are installed.
    Mapping {
        old: "FTS Mic",
        id: "fts:mic-modeling",
        parameters: none,
    },
];

/// Settings whose name differs: (plug-in, old name, the rewrite's name).
pub const RENAMED: &[(&str, &str, &str)] = &[
    // The rewrite's gate calls its range Reduction (`gate::REDUCTION`).
    ("FTS Gate", "Range", "Reduction"),
];

/// Settings the rewrite's effect has no parameter for, and why:
/// (plug-in, old name, why).
pub const NOT_IN_THE_REWRITE: &[(&str, &str, &str)] = &[
    (
        "FTS Gate",
        "Key",
        "the rewrite's gate (gate::parameters: Threshold, Reduction, Length, Mode, Debleed, Ghost, Output) has no key input: it can't be keyed by the trigger",
    ),
    ("FTS Gate", "Attack", "the rewrite's gate has no attack (its envelope is Length and Mode)"),
    ("FTS Gate", "Hold", "the rewrite's gate has no hold"),
    ("FTS Gate", "Release", "the rewrite's gate has no release (its envelope is Length and Mode)"),
];

/// What mapping one effect gives: the slot, and the settings it couldn't
/// carry, each with why.
#[derive(Debug, Clone, PartialEq)]
pub struct Mapped {
    pub slot: Slot,
    pub dropped: Vec<Dropped>,
}

/// A setting not carried, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Dropped {
    pub effect: String,
    pub setting: String,
    pub value: String,
    pub why: String,
}

/// Why an effect couldn't be mapped at all.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Unmapped {
    #[error("{effect} has no effect in the rewrite: {why}")]
    Unavailable { effect: String, why: String },
    #[error("{effect} isn't in the table of old Studio's plug-ins")]
    Unknown { effect: String },
}

/// The mapping for `old`, if there's one.
pub fn mapping(old: &str) -> Option<&'static Mapping> {
    TABLE.iter().find(|mapping| mapping.old == old)
}

/// Note values as the rewrite's time-synced parameters number them
/// (`dsp-core` `time::LABELS`, the order old Studio's plug-ins used too).
pub const NOTES: [&str; 21] = [
    "1/1", "1/1D", "1/1T", "1/2", "1/2D", "1/2T", "1/4", "1/4D", "1/4T", "1/8", "1/8D", "1/8T", "1/16", "1/16D", "1/16T", "1/32", "1/32D", "1/32T", "1/64", "1/64D",
    "1/64T",
];

/// A setting's value text in the rewrite's words, where old Studio's differ.
pub fn convert(effect: &str, name: &str, parameter: &Parameter, value: &str) -> String {
    let steps = matches!(parameter.unit, Unit::Number { decimals: 0 }) && parameter.max == f64::from(NOTES.len() as u32 - 1);
    if name.ends_with("Div") && steps {
        // A note value: its place in the list.
        if let Some(at) = NOTES.iter().position(|note| *note == value) {
            return at.to_string();
        }
    }
    match (effect, value) {
        // A sync switch: on is Sync.
        (_, "Sync") if parameter.unit == Unit::Toggle => "On".into(),
        (_, "Free") if parameter.unit == Unit::Toggle => "Off".into(),
        // The EQ's band shape is spelt as two words.
        ("FTS EQ", "Bandpass") => "Band Pass".into(),
        // An EQ slope is in steps of 6 dB/oct (`eq::MAX_SLOPE`: 6 is 36 dB/oct).
        ("FTS EQ", slope) if name.ends_with("Slope") && slope.ends_with("dB/oct") => {
            let db: f64 = slope.trim_end_matches("dB/oct").trim().parse().unwrap_or(12.0);
            format!("{}", db / 6.0)
        }
        _ => value.into(),
    }
}

/// Where setting `name` is in `parameters`: by its name, or (`Post Shape 6`)
/// the sixth parameter of that name.
pub fn index_of(parameters: &[Parameter], name: &str) -> Option<usize> {
    if let Some(at) = parameters.iter().position(|parameter| parameter.name == name) {
        return Some(at);
    }
    let (base, n) = name.rsplit_once(' ')?;
    let n: usize = n.parse().ok()?;
    parameters.iter().enumerate().filter(|(_, parameter)| parameter.name == base).nth(n.checked_sub(1)?).map(|(at, _)| at)
}

/// `fx` as a slot of the rewrite's (id `SlotId(0)`: whoever adds it picks
/// one), with `filled` putting values into a setting's `{hz}`-style holes.
pub fn map(fx: &Fx, filled: &dyn Fn(&str) -> String) -> Result<Mapped, Unmapped> {
    if let Some(why) = &fx.unavailable {
        return Err(Unmapped::Unavailable {
            effect: fx.effect.clone(),
            why: why.into(),
        });
    }
    let Some(mapping) = mapping(&fx.effect) else {
        return Err(Unmapped::Unknown { effect: fx.effect.clone() });
    };
    let parameters = (mapping.parameters)();
    let mut slot = Slot::new(SlotId(0), EffectId::new(mapping.id), fx.effect.clone());
    slot.enabled = fx.on;
    let mut dropped = Vec::new();
    let mut set = |index: usize, value: f64| match slot.params.binary_search_by_key(&(index as u32), |param| param.index) {
        Ok(at) => slot.params[at].value = value,
        Err(at) => slot.params.insert(at, ParamValue { index: index as u32, value }),
    };
    let mut settings: Vec<(String, String)> = fx.set.iter().map(|(name, value)| (name.clone(), filled(value))).collect();
    if let Some(pattern) = &fx.rest_off {
        // Every numbered one after those set: off.
        for n in 1.. {
            let name = pattern.replace("{n}", &n.to_string());
            if index_of(&parameters, &name).is_none() {
                break;
            }
            if !settings.iter().any(|(set, _)| *set == name) {
                settings.push((name, "Off".into()));
            }
        }
    }
    for (name, value) in settings {
        let drop = |why: String| Dropped {
            effect: fx.effect.clone(),
            setting: name.clone(),
            value: value.clone(),
            why,
        };
        if let Some((.., why)) = NOT_IN_THE_REWRITE.iter().find(|(effect, old, _)| *effect == fx.effect && *old == name) {
            dropped.push(drop((*why).into()));
            continue;
        }
        let new_name = RENAMED.iter().find(|(effect, old, _)| *effect == fx.effect && *old == name).map_or(name.as_str(), |(.., new)| new);
        let Some(index) = index_of(&parameters, new_name) else {
            dropped.push(drop(format!("{} has no parameter {new_name}", mapping.id)));
            continue;
        };
        let parameter = &parameters[index];
        match parameter.parse(&convert(&fx.effect, &name, parameter, &value)) {
            Ok(plain) => set(index, parameter.normalize(plain).get()),
            Err(why) => dropped.push(drop(why.to_string())),
        }
    }
    Ok(Mapped { slot, dropped })
}
