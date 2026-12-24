//! Ignition's screens, in the family's window (`app-frame`), amber on the
//! family's neutral greys: a lighting desk on a phone, an iPad and a laptop.
//!
//! ```text
//! ┌ strip: the song (Home) · stage · OUTPUT · tempo · master · BLACKOUT ┐
//! │ the stage's picture, which can be turned off                        │
//! │ the page: Live · Show · Looks · FX · Rig (or Home)                  │
//! │ the song's bar and the transport                                    │
//! └ the shell's foot: the five pages ───────────────────────────────────┘
//! ```
//!
//! - [`shell`]: the window ([`shell::IgnitionFrame`]), the live strip and
//!   the foot; what the app tells it is a [`shell::Desk`].
//! - [`pages`]: one page picked by its tab ([`pages::Pages`]), the stage
//!   and the arrangement beside it on a wide window.
//! - [`busk`], [`show`], [`looks`], [`groups`], [`fx`], [`rig`], [`home`]:
//!   the pages. Every press is `launcher-model`'s own (a `BuskPress`, a
//!   `DeskPress`, a `LightAsk`…): the pages draw and ask, nothing else.
//! - [`gels`]: gels, a hue pad and the last colours; [`stage`]: position
//!   presets where they are on the stage.
//! - [`safety`]: black out and panic, from any page.
//! - [`parts`]: faders, guarded buttons and the pointer they share;
//!   [`picture`]: a look and an effect, drawn small.

pub mod busk;
pub mod fx;
pub mod gels;
pub mod groups;
pub mod home;
pub mod looks;
pub mod pages;
pub mod parts;
pub mod picture;
pub mod rig;
pub mod safety;
pub mod shell;
pub mod show;
pub mod stage;

/// The pages' one stylesheet.
pub const STYLE: &str = include_str!("../assets/ignition.css");

/// Ignition's accent, and the ink on it (docs/apps.md, "Each app its own look").
pub const AMBER: &str = "#ff8a2b";
pub const AMBER_INK: &str = "#190b04";

/// The made-up show names this crate as the example that draws it does.
#[cfg(test)]
extern crate self as ignition_pages;
#[cfg(test)]
mod tests;
