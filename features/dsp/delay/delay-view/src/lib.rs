//! The delay's face (old Studio's `plugin-ui` `delay::ui`, moved as is): its
//! editor, faces and visualiser.

#[cfg(feature = "delay-ui")]
pub mod ui;

/// Its faces in the `face` kit's registry, each drawn from its contract's
/// parameters by the kit's hardware (`face::hardware`).
#[cfg(feature = "faces")]
pub mod registered;

#[cfg(test)]
mod tests;
