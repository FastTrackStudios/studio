//! What envelopes hold an effect's parameters at, over those set by hand.

use alloc::vec::Vec;

use crate::{Normalized, Parameter};

/// An effect's parameters as its envelopes hold them: told a value, a
/// parameter keeps it over the one set by hand until they're let go
/// ([`release`](Automated::release)). Allocates only when it's made.
#[derive(Debug, Clone)]
pub struct Automated {
    parameters: Vec<Parameter>,
    held: Vec<Option<f64>>,
    moved: bool,
}

impl Automated {
    #[must_use]
    pub fn new(parameters: Vec<Parameter>) -> Automated {
        Automated {
            held: alloc::vec![None; parameters.len()],
            parameters,
            moved: false,
        }
    }

    /// Parameter `index`'s value at `position` (0 to 1); none for one that
    /// isn't there or takes no automation.
    #[must_use]
    pub fn plain(&self, index: u32, position: f64) -> Option<f64> {
        let parameter = self.parameters.get(index as usize).filter(|parameter| parameter.automatable)?;
        position.is_finite().then(|| parameter.plain(Normalized::new(position)))
    }

    /// Hold parameter `index` at `value`, a plain one.
    pub fn hold(&mut self, index: u32, value: f64) {
        if let Some(held) = self.held.get_mut(index as usize)
            && *held != Some(value)
        {
            *held = Some(value);
            self.moved = true;
        }
    }

    /// Hold parameter `index` at `position` (0 to 1).
    pub fn hold_at(&mut self, index: u32, position: f64) {
        if let Some(value) = self.plain(index, position) {
            self.hold(index, value);
        }
    }

    /// Let every parameter go: the values set by hand play again.
    pub fn release(&mut self) {
        for held in &mut self.held {
            self.moved |= held.take().is_some();
        }
    }

    /// Whether any is held.
    #[must_use]
    pub fn holds(&self) -> bool {
        self.held.iter().any(Option::is_some)
    }

    /// Whether what's held changed since this was last asked.
    pub fn moved(&mut self) -> bool {
        core::mem::take(&mut self.moved)
    }

    /// `values` (set by hand, in the parameters' order) with what's held.
    pub fn over(&self, values: &mut [f64]) {
        for (value, held) in values.iter_mut().zip(&self.held) {
            if let Some(held) = held {
                *value = *held;
            }
        }
    }
}
