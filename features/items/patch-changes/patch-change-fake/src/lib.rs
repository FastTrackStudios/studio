//! A patch change mapping in memory, for tests: the sounds it was given.

use std::collections::BTreeMap;

use patch_change::{Resolved, SoundTarget};

/// Sounds by name, each to what it resolves to.
#[derive(Clone, Debug, Default)]
pub struct FakeTarget {
    pub sounds: BTreeMap<String, Resolved>,
}

impl FakeTarget {
    /// A target with these sounds, in order, each on parameter `slot`'s
    /// first, at its place.
    #[must_use]
    pub fn with(slot: u64, names: &[&str]) -> FakeTarget {
        let address = parameters::Address::new(parameters::Holder::Slot(slot), parameters::ParameterId::Number(0));
        let sounds = names
            .iter()
            .enumerate()
            .map(|(place, name)| {
                (
                    (*name).to_owned(),
                    Resolved {
                        address: address.clone(),
                        value: patch_change::place_value(place),
                        name: (*name).to_owned(),
                        colour: "#888888".into(),
                    },
                )
            })
            .collect();
        FakeTarget { sounds }
    }
}

impl SoundTarget for FakeTarget {
    fn resolve(&self, sound: &str) -> Option<Resolved> {
        self.sounds.get(sound).cloned()
    }

    fn sounds(&self) -> Vec<(String, Resolved)> {
        let mut sounds: Vec<(String, Resolved)> = self
            .sounds
            .iter()
            .map(|(name, resolved)| (name.clone(), resolved.clone()))
            .collect();
        sounds.sort_by(|a, b| a.1.value.total_cmp(&b.1.value));
        sounds
    }

    /// The first of its sounds.
    fn opening(&self) -> Option<Resolved> {
        self.sounds().into_iter().next().map(|(_, resolved)| resolved)
    }
}

#[cfg(test)]
mod tests;
