//! Dynamics: the compressor (styles, models, hardware profiles, multiband,
//! lookahead chain) and the drum gate. One crate for the family; the two
//! modules are the old `dsp::comp` and `dsp::gate`, unchanged.
// Ported as it was: the old workspace denied pedantic (its #[expect]s go unmet here); gate/filter.rs's 1.618 is a measured Butterworth coefficient, and the constant would change its value.
#![allow(unfulfilled_lint_expectations, clippy::approx_constant)]

extern crate alloc;

pub mod comp;
pub mod gate;
