//! FastTrackStudio's planning pages (docs/apps.md, "FastTrackStudio"):
//! Home's sets, a setlist's running order (Coordinate), its lineup. Every
//! press is a [`setlist::SetlistAction`] decided by [`model`]'s pure
//! functions; [`view`] draws them in Dioxus with the family's tokens
//! (`launcher_view::theme`, set by the page) and [`STYLE`].

pub mod icons;
pub mod model;
pub mod view;

/// The pages' stylesheet, over the shell's tokens (`--desk`, `--accent`…).
pub const STYLE: &str = include_str!("../assets/hub.css");

#[cfg(test)]
mod tests;
