//! An effect's faces and its Pro, as data: the package format a face or a
//! skin is shared in, checked against the effect's engine before it is
//! used, and the pure translation between a face's controls and the
//! engine's parameters.
//!
//! An effect has one engine state (its contract's parameters, a block's
//! `params`). Every view of it is a **package**: a folder with a manifest
//! ([`manifest::FILE`], `face.styx`) and a Frame document.
//!
//! - A **Pro** ([`PackageKind::Pro`]) has a control for every parameter
//!   the effect had when it was made; one it got since is marked.
//! - A **face** ([`PackageKind::Face`]) shows one algorithm (an LA-2A) with
//!   its own controls, each writing parameters through a value law.
//!
//! Switching views changes no parameter except the algorithm a face
//! selects ([`Face::enter`]): what was dialled on a face is the Pro's
//! starting point, and what was set in Pro is kept on a face that can't
//! show it ([`Face::pro_settings`], cleared by [`Face::clear_pro_settings`]).
//!
//! [`check`] refuses a package with every reason at once and never panics,
//! so a library folder can hold anything.

mod check;
mod face;
pub mod host;
pub mod law;
pub mod manifest;
pub mod named;
pub mod phone;
mod schema;

pub use self::check::{Refusal, check, dimensions};
pub use self::face::{
    BYPASS, Control, DEFAULT_TEMPO, Edit, Face, FileEdit, Files, Held, NOTES, Refused, Role, Synced, TEMPO, View, nearest_note, note_beats,
    tempo, typed_beats,
};
pub use self::manifest::{Also, Drawing, Law, Manifest, PackageKind, Place, SyncedSpec};
pub use self::schema::{Added, Algorithms, Schema};

/// A manifest's text read as a manifest (not yet checked).
///
/// # Errors
/// Text that isn't a manifest, with where and why.
pub fn read(text: &str) -> Result<Manifest, String> {
    facet_styx::from_str(text).map_err(|e| e.to_string())
}

/// A manifest's text as a face of `schema`'s effect: read, then checked.
///
/// # Errors
/// Unreadable text, or [`check`]'s refusal.
pub fn load(text: &str, schema: &Schema, package: &str) -> Result<Face, Refusal> {
    let manifest = read(text).map_err(|why| Refusal {
        package: package.into(),
        reasons: vec![format!("{}: {why}", manifest::FILE)],
    })?;
    check(&manifest, schema)
}

#[cfg(test)]
mod tests;
