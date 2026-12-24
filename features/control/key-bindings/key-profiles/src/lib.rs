//! Studio's keymap files, read into the `key-bindings` contract.
//!
//! The styx keymap format ([`proto`]: `KeybindDef`, contexts, sections,
//! profiles, which-key trees), read into the contract's
//! [`key_bindings::Profile`] ([`bridge`], [`loader`]). A binding names
//! what Studio runs in its own words (`command.toggle_mixer`,
//! `transport.play`); the keymaps themselves are `factory-settings`' (the
//! factory's) and a person's own. Looking keys up is the contract's
//! (`KeyBindings::lookup`); running what a binding names is the app's.
//!
//! (The REAPER profiles this read once, five of them binding REAPER's
//! action numbers, are gone: Studio's keys are its own.)

#![deny(unsafe_code)]
// Ported as is; lints are addressed in the later full pass.
#![allow(clippy::all, clippy::pedantic)]

pub mod bridge;
pub mod loader;
pub mod proto;

pub use loader::{Definitions, Profile, definitions_from, list_profiles, load_profile_dir, load_profile_from, profile_from_section_str};
