//! `daw-theme`: the contract between a theme pack and the views that draw
//! a DAW (the arrangement and its track panel, the mixer, the MIDI editor).
//!
//! - [`spec`]: every token, part and field a pack can implement, versioned.
//! - [`view`]: what each view declares it draws with ([`view::Uses`]),
//!   held to the spec.
//! - [`pack`]: a pack on disk (`themes/`, an optional `pack.styx`) and its
//!   themes, compiled with Frame.
//! - [`source`]: a pack's link (`owner/repo[@rev]`, a GitHub URL, a
//!   folder), installed with `git` into a cache, pinned by commit.
//! - [`audit`]: a theme held to what makes it usable: complete, readable,
//!   its track colours told apart, its meters in order.
//! - [`check`]: a theme held to the spec — what it names that the spec
//!   lacks, what it leaves out and what that falls back to.
//! - [`tokens`]: a token's value, with the spec's fallback when a pack
//!   leaves it out.
//! - [`watch`]: noticing a theme's files change, for live reload.
//! - [`library`]: the packs a host installed and the theme it shows.
//! - [`look`]: the app's whole look as one typed value ([`look::Look`]),
//!   read from a pack's theme, the default FTS's built-in pack; and
//!   [`current`], the look a window shows, switched while it runs.
//! - [`gallery`]: the showcase shots every pack is pictured in, held to
//!   the spec, and the page a pack keeps beside the pictures.
//!
//! The views implement the spec (Studio's `daw-view-kit`); the packs are
//! `studio-<name>-theme` repositories of Frame documents. Every view loads
//! the same pack, so a mute looks the same on a strip as in the track panel.

pub mod audit;
pub mod check;
pub mod gallery;
pub mod library;
pub mod look;
pub mod pack;
pub mod pages;
pub mod readme;
pub mod source;
pub mod spec;
pub mod tokens;
pub mod view;
pub mod watch;

// The Dioxus side: the theme provider, its stylesheet and the class merger
// (copied from architect-ui, which the rewrite does not depend on).
#[cfg(feature = "dioxus")]
pub mod cn;
#[cfg(feature = "dioxus")]
pub mod current;
#[cfg(feature = "dioxus")]
pub mod provider;
/// The base stylesheet: the theme tokens' default values and the classes the
/// screens use (architect-ui's `THEME_CSS`, `assets/fts-theme.css`).
#[cfg(feature = "dioxus")]
pub const THEME_CSS: &str = include_str!("../assets/fts-theme.css");

pub use check::{Report, check, check_compiled};
pub use look::{Color, Look, LookError, TokenError};
pub use pack::{Pack, ThemeDef};
pub use source::{Installed, Source, install};
pub use tokens::{Resolved, Tokens};
pub use view::Uses;
pub use watch::Watch;

#[cfg(test)]
mod tests;
