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

    /// Hold parameter `index` at `position` (0 to 1), unless it isn't there
    /// or takes no automation.
    pub fn hold(&mut self, index: u32, position: f64) {
        let Some(parameter) = self.parameters.get(index as usize).filter(|parameter| parameter.automatable) else {
            return;
        };
        if !position.is_finite() {
            return;
        }
        let value = Some(parameter.plain(Normalized::new(position)));
        if let Some(held) = self.held.get_mut(index as usize)
            && *held != value
        {
            *held = value;
            self.moved = true;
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

    /// `values` (set by hand, in the parameters' order) with what's held
    /// over them. What an envelope can't move (it would change the latency,
    /// or need an engine made elsewhere) `fits` says no to: it's passed
    /// over, and asked again each time, since a change by hand can let it in.
    pub fn over<const N: usize>(&self, values: &mut [f64; N], fits: impl Fn(&[f64; N]) -> bool) {
        for (index, held) in self.held.iter().enumerate().take(N) {
            let Some(held) = held else { continue };
            let before = core::mem::replace(&mut values[index], *held);
            if !fits(values) {
                values[index] = before;
            }
        }
    }
}
