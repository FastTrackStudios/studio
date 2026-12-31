//! The multi-tool (#1138): zones over a selection, each a different
//! transform, so where a drag starts picks what it does and the choice is
//! seen rather than remembered.
//!
//! An editor publishes nothing new for it: its own tool draws [`marks`]
//! over the selection's box, hands each input to [`Gesture::input`] first,
//! and turns the points a [`Step::Shape`] carries into its own action.
//! Every step is worked out from what was captured at the press, never from
//! the step before, so a long drag adds no rounding.

mod gesture;
mod shape;

pub use gesture::{Gesture, Selection, Step, marks};
pub use shape::{Capture, Pt, Taper, Zone, apply};

#[cfg(test)]
mod tests;
