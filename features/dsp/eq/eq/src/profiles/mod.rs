//! EQ hardware profiles — parameter mappings and constraints. Moved from
//! `eq-dsp`; the stepped values come from [`crate::hardware`].
//!
//! A profile defines:
//! - Which controls appear (knobs, switches, stepped selectors)
//! - How each control maps to `EqChain` parameters
//! - Constraints (locked frequencies, stepped values, linked params)
//!
//! Profiles are pure data + mapping functions. No GUI, no framework deps.
#![allow(clippy::type_complexity)]

pub mod api_550a;
pub mod control;
pub mod core;
pub mod neve_1073;
pub mod pultec;
pub mod ssl_e;
pub mod ssl_g;

pub use self::core::{Constraint, ParamMapping, Profile, ProfileControl};
