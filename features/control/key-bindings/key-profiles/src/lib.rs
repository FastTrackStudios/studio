//! Studio's keybind files, read into the `key-bindings` contract.
//!
//! The styx keybind format written for REAPER ([`proto`]: `KeybindDef`,
//! contexts, sections, profiles, which-key trees, overlays, workflows and
//! the `InputConfigService` shapes), read into the contract's
//! [`key_bindings::Profile`] ([`bridge`], [`loader`]), and the five shipped
//! profiles compiled in ([`embedded`]). Looking keys up is the contract's
//! (`KeyBindings::lookup`); running what a binding names is the app's.
//!
//! (architect-input, old architect's keymap engine, is no longer used: its
//! `KeymapConfig`, modes and which-key types are replaced by the
//! contract's, and the vim-modal default keymap it read, `defaults/
//! keymap.styx` with `load_default_config` and the user keymap file, is
//! removed with it. Mouse wheel bindings aren't read: the contract has none.)

#![deny(unsafe_code)]
// Ported as is; lints are addressed in the later full pass.
#![allow(clippy::all, clippy::pedantic)]

pub mod bridge;
pub mod commands;
pub mod embedded;
pub mod loader;
pub mod proto;

pub use loader::{Profile, list_profiles, load_profile_dir, load_profile_from, profile_from_section_str};
