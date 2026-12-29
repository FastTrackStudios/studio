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
    /// Those the effect got later, where `param`'s list couldn't grow.
    pub added: Option<Added>,
}

/// Algorithms with a parameter of their own, which goes before the first:
/// songs have a choice saved as its share of the list, so a longer list
/// would open them on others.
#[derive(Debug, Clone, PartialEq)]
pub struct Added {
    /// The parameter's id. At 0 it picks none.
    pub param: String,
    /// Each one's id and its name, the first at 1.
    pub algorithms: Vec<(String, String)>,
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
        let listed = algorithms.values.iter().find(|(name, _)| name == id);
        listed.map(|(_, value)| (algorithms.param.as_str(), *value)).or_else(|| {
            let added = algorithms.added.as_ref()?;
            let at = added.algorithms.iter().position(|(name, _)| name == id)?;
            Some((added.param.as_str(), (at + 1) as f64))
        })
    }

    /// The parameter of the algorithms the effect got later.
    #[must_use]
    pub fn added_param(&self) -> Option<&str> {
        Some(&self.algorithm.as_ref()?.added.as_ref()?.param)
    }

    /// The one of those `held` selects: its id and its name.
    #[must_use]
    pub fn added_algorithm(&self, held: &BTreeMap<String, f64>) -> Option<&(String, String)> {
        let added = self.algorithm.as_ref()?.added.as_ref()?;
        let at = self.value(held, &added.param).round();
        // A song from a newer build may have one this build hasn't: its last.
        let n = (at as usize).min(added.algorithms.len());
        added.algorithms.get(n.checked_sub(1)?)
    }

    /// The algorithm `held` selects, by id.
    #[must_use]
    pub fn selected_algorithm(&self, held: &BTreeMap<String, f64>) -> Option<&str> {
        if let Some((id, _)) = self.added_algorithm(held) {
            return Some(id);
        }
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
