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

/// Every built-in effect's schema.
#[must_use]
pub fn all() -> Vec<Schema> {
    vec![comp()]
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
}
