//! A preset library for tests that keeps the contract's rules
//! (`signal-conformance`): the factory's presets as given, read only, and
//! the user's in memory, each action decided by [`Presets::apply`].

use std::sync::{Mutex, MutexGuard, PoisonError};

use signal::{Chain, PresetAction, PresetId, PresetLibrary, Presets, SignalError};

pub struct MemoryPresets {
    factory: Presets,
    user: Mutex<Presets>,
}

impl MemoryPresets {
    /// A library shipped with `factory`, the user's empty.
    #[must_use]
    pub fn new(factory: Presets) -> MemoryPresets {
        MemoryPresets {
            factory,
            user: Mutex::new(Presets::default()),
        }
    }

    fn user(&self) -> MutexGuard<'_, Presets> {
        self.user.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl PresetLibrary for MemoryPresets {
    fn presets(&self) -> Presets {
        self.factory.with(&self.user())
    }

    fn apply(&self, chain: Chain, action: PresetAction) -> Result<Chain, SignalError> {
        action.check_factory(&self.factory)?;
        let mut user = self.user();
        let (all, chain) = self.factory.with(&user).apply(&chain, &action)?;
        *user = all.without(&self.factory);
        Ok(chain)
    }

    fn is_factory(&self, id: PresetId) -> bool {
        self.factory.level(&id).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    signal_conformance::suite!(MemoryPresets::new);
}
