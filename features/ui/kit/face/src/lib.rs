//! Faces: what a processor looks like, in each of a few **form factors**,
//! defined once here and used by every chain view.
//!
//! - `face_form::FormFactor` (its own crate, plain data): the shapes a face comes in, taken from what the old
//!   faces are (`plugin-faces`, `fts-audio-ui`'s editor forms): a block of
//!   Signal's routing grid, a strip in a track's FX lane (one of two stacked,
//!   or alone), a pedal, an amp head, a rack unit, a 500-series module, the
//!   plug-in's own panel, and a mini. Each has its [`SizeRule`] and what it
//!   must expose ([`Exposes`]).
//! - [`ProcessorFaces`]: what a processor's `-view` crate declares, beside
//!   the processor (`reverb-view`'s `FACES`): "I have a face for these form
//!   factors", each a render function over [`FaceProps`].
//! - [`Registry`]: every processor's declaration, put together by the
//!   assembly. A chain view asks it by processor id and form factor
//!   ([`Registry::face`]) and draws [`ProcessorFace`]: the processor's own,
//!   or the [`GenericFace`] built from its parameter list alone, so every
//!   processor has a face in every form factor, a hosted plug-in included.
//!
//! Splitting `plugin-faces` into per-processor crates is not done here:
//! `README.md` says how it would go and what stops it.

mod generic;
pub mod hardware;
mod registry;

pub use self::generic::{DragSurface, GenericFace, Renders, TRACK, generic_face};
pub use self::registry::{FaceProps, PanelChange, PanelSession, ProcessorFace, ProcessorFaces, Registry, Render, Resolved};

#[cfg(test)]
mod tests;
