//! What an effect's engine holds, as a package is checked against it: its
//! parameters (the effect contract's), the parameter that picks its
//! algorithm, and the analysis feeds its meters can show.

use std::collections::BTreeMap;

use parameters::{Parameter, ParameterId};

/// One effect's engine state, described.
#[derive(Debug, Clone, PartialEq)]
pub struct Schema {
    /// The effect's name, as packages target it (`comp`).
    pub effect: String,
    /// The parameter schema's version: raised when a parameter a package
    /// may map is renamed, removed or changes its units.
    pub version: u32,
    /// Every parameter, the contract's (`comp::parameters`).
    pub parameters: Vec<Parameter>,
    /// The parameter that picks the algorithm, if the effect has several.
    pub algorithm: Option<Algorithms>,
    /// The analysis feeds a meter can show (`gain_reduction`, `input`…).
    pub feeds: Vec<String>,
}

/// The parameter that picks an effect's algorithm and its value for each.
#[derive(Debug, Clone, PartialEq)]
pub struct Algorithms {
    /// The parameter's id (`profile`).
    pub param: String,
    /// Each algorithm's id (`la2a`) and the parameter's value for it.
    pub values: Vec<(String, f64)>,
}

impl Schema {
    /// The parameter with id `id`.
    #[must_use]
    pub fn parameter(&self, id: &str) -> Option<&Parameter> {
        self.parameters
            .iter()
            .find(|p| matches!(&p.id, ParameterId::Name(name) if name == id))
    }

    /// The parameter's value for algorithm `id`.
    #[must_use]
    pub fn algorithm_value(&self, id: &str) -> Option<(&str, f64)> {
        let algorithms = self.algorithm.as_ref()?;
        algorithms
            .values
            .iter()
            .find(|(name, _)| name == id)
            .map(|(_, value)| (algorithms.param.as_str(), *value))
    }

    /// The algorithm `held` selects, by id.
    #[must_use]
    pub fn selected_algorithm(&self, held: &BTreeMap<String, f64>) -> Option<&str> {
        let algorithms = self.algorithm.as_ref()?;
        let value = self.value(held, &algorithms.param);
        algorithms
            .values
            .iter()
            .find(|(_, v)| (v - value).abs() < 0.5)
            .map(|(name, _)| name.as_str())
    }

    /// Parameter `id`'s value in `held`, its default where `held` has none.
    #[must_use]
    pub fn value(&self, held: &BTreeMap<String, f64>, id: &str) -> f64 {
        held.get(id)
            .copied()
            .or_else(|| self.parameter(id).map(|p| p.default))
            .unwrap_or_default()
    }

    /// Every parameter's id.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.parameters.iter().filter_map(|p| match &p.id {
            ParameterId::Name(name) => Some(name.as_str()),
            ParameterId::Number(_) => None,
        })
    }
}
