//! Fixture state to DMX: each fixture's attributes (dimmer 0 to 1, pan and
//! tilt in degrees, colour as levels or an intent) become bytes at its
//! addresses through its mode's channel map.
//!
//! In old Studio this lived in the 3D stage (`ignition-viz`'s `show.rs`),
//! which was the only thing that sent DMX; here it is a library, so the
//! show engine encodes what it plays and the stage only decodes. Moved as
//! it was, with its tests:
//!
//! - [`encode`]: one frame's bytes: the colour solve onto a fixture's
//!   emitters or the nearest slot of its wheel, 16-bit pan and tilt on a
//!   mode with fine channels, curves, lamps of one fixture sharing a
//!   level, every mirror of a multipatch, parked channels over all.
//! - [`profile`]: a type as output sees it (emitters, wheel, preference,
//!   declared colour space, rest values).
//! - [`table`]: the patch by console channel, from the project's `patch`
//!   and `fixture` library or from a venue's records and the fixture
//!   documents.

pub mod encode;
pub mod profile;
pub mod table;

pub use encode::{
    CHANNELS, OutputFrame, Universes, attribute_value_of_byte, each_byte, encode, encode_attribute, encode_attribute_byte, encode_in,
    encode_values, solve_intent, solve_intent_in,
};
pub use profile::{ColorWheelSlot, DeclaredColorSpace, FixtureEmitters, FixtureProfile, typical_emitter};
pub use table::{PatchTable, Patched, VenueFixture, profile_for, profile_of};

#[cfg(test)]
mod tests;
