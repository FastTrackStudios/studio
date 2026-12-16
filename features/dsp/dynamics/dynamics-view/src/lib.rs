//! The compressor's face (old Studio's `plugin-ui` `comp::ui`, moved as is):
//! the compressor and limiter editors, their faces, meters and visualiser.

#[cfg(feature = "comp-ui")]
pub mod ui;

/// Its faces in the `face` kit's registry, each drawn from its contract's
/// parameters by the kit's hardware (`face::hardware`).
#[cfg(feature = "faces")]
pub mod registered;

#[cfg(test)]
mod tests;
