//! The saturator's face: its editor, faces, emphasis panel and the transfer curve, harmonics and bands (old Studio's `plugin-ui`
//! `saturate::ui`, moved as is).

#[cfg(feature = "saturate-ui")]
pub mod ui;

/// Its faces in the `face` kit's registry, each drawn from its contract's
/// parameters by the kit's hardware (`face::hardware`).
#[cfg(feature = "faces")]
pub mod registered;

#[cfg(test)]
mod tests;
