//! Dynamics: the compressor (styles, models, hardware profiles, multiband,
//! lookahead chain), the drum gate and the brickwall limiter. One crate for
//! the family; `comp` and `gate` are the old `dsp::comp` and `dsp::gate`,
//! `limiter` the old FTS Limiter plug-in's engine. Their parameters, and
//! the tables they're made from, are the `comp`, `gate` and `limiter`
//! contracts'.
// Ported as it was: the old workspace denied pedantic (its #[expect]s go unmet here); gate/filter.rs's 1.618 is a measured Butterworth coefficient, and the constant would change its value.
#![allow(unfulfilled_lint_expectations, clippy::approx_constant)]

extern crate alloc;

pub mod comp;
pub mod gate;
pub mod history;
pub mod limiter;
pub mod panel;
pub mod trace;

#[cfg(test)]
mod tests;
