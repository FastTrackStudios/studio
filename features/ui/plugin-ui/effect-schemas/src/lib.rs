//! Each built-in effect's engine state as a face package is checked
//! against it ([`effect_face::Schema`]): its contract's parameters, the
//! parameter that picks its algorithm, its analysis feeds, and the schema
//! version packages name.
//!
//! **Raise an effect's version** when a parameter a package may map is
//! renamed, removed or changes its units: a package written for the newer
//! one is then refused by an older Studio rather than misread. Adding a
//! parameter needs no new version (an old face just doesn't show it; an old
//! Pro is refused for leaving it out, which is the truth).

use effect_face::{Algorithms, Schema};

/// The compressor's schema version.
pub const COMP_VERSION: u32 = 1;

/// The EQ's schema version.
pub const EQ_VERSION: u32 = 1;

/// The EQ's analysis feeds: its analyser's spectra (`eq-engine` pushes
/// the stage's input before it, its output after it, and the key when
/// it has one).
/// The EQ engine's spectra, and the levels into and out of its block (the
/// chain's taps, which the host feeds for any block).
const EQ_FEEDS: &[&str] = &["spectrum", "spectrum_input", "spectrum_sidechain", "input", "output"];

/// The analysis feeds every dynamics effect's meters can show.
const DYNAMICS_FEEDS: &[&str] = &[
    "gain_reduction",
    "input",
    "output",
    "gain_reduction_history",
    "input_history",
    "output_history",
];

/// The compressor (`comp`): one stage's parameters, its profiles as its
/// algorithms.
#[must_use]
pub fn comp() -> Schema {
    Schema {
        effect: "comp".into(),
        version: COMP_VERSION,
        parameters: comp::parameters(),
        algorithm: Some(Algorithms {
            param: comp::id::PROFILE.into(),
            values: comp::profiles::PROFILES
                .iter()
                .enumerate()
                .map(|(at, p)| (p.id.to_string(), at as f64))
                .collect(),
        }),
        feeds: DYNAMICS_FEEDS.iter().map(|f| (*f).to_string()).collect(),
    }
}

/// The gate's schema version.
pub const GATE_VERSION: u32 = 1;

/// The gate (`gate`): its style (Classic, Drum) as its algorithm.
#[must_use]
pub fn gate() -> Schema {
    Schema {
        effect: "gate".into(),
        version: GATE_VERSION,
        parameters: gate::parameters(),
        algorithm: Some(Algorithms {
            param: gate::id::STYLE.into(),
            values: gate::STYLE_NAMES.iter().enumerate().map(|(at, name)| (name.to_lowercase(), at as f64)).collect(),
        }),
        feeds: DYNAMICS_FEEDS.iter().map(|f| (*f).to_string()).collect(),
    }
}

/// The de-esser's schema version.
pub const DEESSER_VERSION: u32 = 1;

/// The de-esser (`de-esser`): one algorithm; the spectrum it listens to
/// besides the dynamics feeds.
#[must_use]
pub fn deesser() -> Schema {
    Schema {
        effect: "de-esser".into(),
        version: DEESSER_VERSION,
        parameters: deesser::parameters(),
        algorithm: None,
        feeds: DYNAMICS_FEEDS.iter().map(|f| (*f).to_string()).chain(["spectrum".to_string()]).collect(),
    }
}

/// The EQ (`eq`): one stage's parameters, its models as its algorithms.
#[must_use]
pub fn eq() -> Schema {
    Schema {
        effect: "eq".into(),
        version: EQ_VERSION,
        parameters: eq::parameters(),
        algorithm: Some(Algorithms {
            param: eq::id::MODEL.into(),
            values: eq::MODELS.iter().enumerate().map(|(at, m)| (m.id.to_string(), at as f64)).collect(),
        }),
        feeds: EQ_FEEDS.iter().map(|f| (*f).to_string()).collect(),
    }
}

/// The levels into and out of a block: the chain's taps either side of it,
/// which the host feeds for any effect.
const LEVEL_FEEDS: &[&str] = &["input", "output"];

/// The limiter's schema version.
pub const LIMITER_VERSION: u32 = 1;

/// The limiter (`limiter`).
#[must_use]
pub fn limiter() -> Schema {
    Schema { effect: "limiter".into(), version: LIMITER_VERSION, parameters: limiter::parameters(), algorithm: None, feeds: LEVEL_FEEDS.iter().map(|f| (*f).to_string()).collect() }
}

/// The transient designer's schema version.
pub const TRANSIENT_VERSION: u32 = 1;

/// The transient designer (`transient`).
#[must_use]
pub fn transient() -> Schema {
    Schema { effect: "transient".into(), version: TRANSIENT_VERSION, parameters: transient::parameters(), algorithm: None, feeds: LEVEL_FEEDS.iter().map(|f| (*f).to_string()).collect() }
}

/// The saturator's schema version.
pub const SATURATION_VERSION: u32 = 1;

/// The saturator (`saturation`): its profiles (the "Space") as its
/// algorithms, by their persisted ids. No feeds: its engine publishes no
/// analysis (the multiband monitor's band spectra and source levels are
/// read through `saturation-dsp`'s own slot, not the block's feeds).
#[must_use]
pub fn saturation() -> Schema {
    Schema {
        effect: "saturation".into(),
        version: SATURATION_VERSION,
        parameters: saturation::parameters(),
        algorithm: Some(Algorithms {
            param: saturation::id::PROFILE.into(),
            values: saturation::profiles::PROFILES
                .iter()
                .enumerate()
                .map(|(at, p)| (p.id.to_string(), at as f64))
                .collect(),
        }),
        feeds: Vec::new(),
    }
}

/// Every built-in effect's schema.
#[must_use]
pub fn all() -> Vec<Schema> {
    vec![comp(), gate(), deesser(), eq(), limiter(), transient(), saturation()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_compressor_picks_the_la2a_by_its_profile() {
        let schema = comp();
        assert_eq!(schema.algorithm_value("la2a"), Some(("profile", 2.0)));
        assert!(schema.parameter("la2a_peak_reduction").is_some());
    }

    #[test]
    fn the_eq_picks_its_hardware_models_by_the_model() {
        let schema = eq();
        assert_eq!(schema.algorithm_value("parametric"), Some(("model", 0.0)));
        assert_eq!(schema.algorithm_value("neve_1073"), Some(("model", 2.0)));
        assert_eq!(schema.parameters.len(), eq::PARAMETER_COUNT);
        assert!(schema.parameter("freq_24").is_some());
    }

    #[test]
    fn the_saturator_picks_its_profile_by_its_id() {
        let schema = saturation();
        assert_eq!(schema.algorithm_value("triode"), Some(("profile", 0.0)));
        assert_eq!(schema.algorithm_value("tape"), Some(("profile", 2.0)));
        assert_eq!(schema.parameters.len(), saturation::PARAMETER_COUNT);
        assert!(schema.parameter("mod_target_50").is_some());
        assert!(schema.feeds.is_empty());
    }
}
