//! The reverb's parameters, by id. **To be replaced** by the `reverb`
//! parameter contract (`rw/signal-contract` is adding it; it wasn't on
//! `rewrite` or that branch when this was written): when it lands, this
//! module goes and its ids, ranges and defaults are that contract's.
//!
//! The seven global controls a reverb slot needs, with `reverb-dsp`'s own
//! ranges and defaults (`ReverbChain`'s fields and `AlgorithmParams`).

use parameters::{Parameter, ParameterId, Unit};

pub const MIX: &str = "mix";
pub const DECAY: &str = "decay";
pub const SIZE: &str = "size";
pub const PREDELAY: &str = "predelay";
pub const DAMPING: &str = "damping";
pub const WIDTH: &str = "width";
pub const LEVEL: &str = "level";

/// Every parameter, in index order (what an effect slot's `ParamValue`
/// index means).
pub fn parameters() -> Vec<Parameter> {
    vec![
        Parameter::new(MIX, "Mix", Unit::Percent, 0.0, 1.0, 0.5),
        Parameter::new(DECAY, "Decay", Unit::Percent, 0.0, 1.0, 0.5),
        Parameter::new(SIZE, "Size", Unit::Percent, 0.0, 1.0, 0.5),
        Parameter::new(PREDELAY, "Pre-delay", Unit::Milliseconds, 0.0, 500.0, 0.0),
        Parameter::new(DAMPING, "Damping", Unit::Percent, 0.0, 1.0, 0.3),
        Parameter::new(WIDTH, "Width", Unit::Percent, 0.0, 2.0, 1.0),
        Parameter::new(LEVEL, "Level", Unit::Decibels, -36.0, 36.0, 0.0),
    ]
}

/// The id of parameter `index`.
pub fn at(index: u32) -> Option<ParameterId> {
    [MIX, DECAY, SIZE, PREDELAY, DAMPING, WIDTH, LEVEL]
        .get(index as usize)
        .map(|name| ParameterId::name(*name))
}
