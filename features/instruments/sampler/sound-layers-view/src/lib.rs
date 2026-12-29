//! A drum kit on screen: the face of a kit of layered sounds
//! (`fts:layers`).
//!
//! The kit as it stands on stage (or as pads), the drum that is chosen with
//! its layers under it, and the sounds there are to choose from beside it.
//! What it shows and edits is one value, the block's saved
//! [`Instrument`](sound_layers::Instrument), and every edit is one of its
//! actions: one step to undo, also a whole drag.
//!
//! What only the app can do, it asks of the [`Host`] the app provides
//! ([`KitHost`], a context): find the sounds, strike a key, have a setting
//! heard while it is still being turned.

mod colour;
mod controls;
mod drums;
mod edit;
mod held;
mod kit;
mod panel;
mod sounds;
mod stage;
#[cfg(test)]
mod tests;

use std::{future::Future, pin::Pin, rc::Rc};

use dioxus::prelude::*;
use face::{FaceProps, ProcessorFaces};
use face_form::FormFactor;
use sound_layers::{Action, Articulation, Sound};

/// Something that takes a while, told when it's there.
pub type Later<T> = Pin<Box<dyn Future<Output = T>>>;

/// A kit that is played by hand: its block, and the block's state as the song
/// has it. An edit made just before may still be on its way to where the song
/// is heard; there, this says which one was meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Played<'a> {
    pub block: &'a str,
    pub state: &'a str,
}

/// What the kit's screen asks of the app it is in.
pub trait Host {
    /// The drum sounds where the song is heard, or why they can't be told.
    fn sounds(&self) -> Later<Result<Vec<Sound>, String>>;
    /// What the sound pack `pack` can play, or why it can't be read.
    fn articulations(&self, pack: String) -> Later<Result<Vec<Articulation>, String>>;
    /// Strike `key` of `kit`, `velocity` hard. It is heard where the song is
    /// heard, and nowhere else.
    fn strike(&self, kit: Played<'_>, key: u8, velocity: u8);
    /// Play `kit` as it is after `turned`, which isn't in the song yet: a
    /// knob is being turned.
    fn hear(&self, kit: Played<'_>, turned: &Action);
    /// The next key is the window's: what was clicked may be gone, and
    /// without this the keys go nowhere until the next click.
    fn give_keys_back(&self) {}
    /// Where the song is heard, as it is said to a person.
    fn place(&self) -> String {
        "this computer".to_owned()
    }
}

/// `state`, a block's, after `turned`: what [`Host::hear`] is to play. None
/// where it holds no kit, or the kit can't become that.
#[must_use]
pub fn turned(state: &str, turned: &Action) -> Option<String> {
    let kit = edit::read(Some(state)).ok()?;
    kit.apply(turned).ok().map(|kit| edit::write(&kit))
}

/// The [`Host`] of the kit's screen, as a context.
#[derive(Clone)]
pub struct KitHost(pub Rc<dyn Host>);

/// How much room the screen takes, in points: its window's inside.
pub const SIZE: (f64, f64) = (900.0, 660.0);

pub static FACES: ProcessorFaces = ProcessorFaces {
    processor: "fts:layers",
    faces: &[
        (FormFactor::Panel, whole),
        (FormFactor::Rack { units: 2 }, small),
        (FormFactor::Block, small),
        (FormFactor::Lane, small),
        (FormFactor::LaneTall, small),
        (FormFactor::Pedal, small),
    ],
    named: &[],
};

fn whole(face: FaceProps) -> Element {
    rsx! { kit::KitFace { face } }
}

/// Where there's no room for a kit: what is in it.
fn small(face: FaceProps) -> Element {
    let state = face.session.as_ref().and_then(|session| session.state.as_deref());
    let says = match edit::read(state) {
        Ok(kit) => {
            let sounds: usize = kit.parts.iter().map(|part| part.layers.len()).sum();
            format!("{}, {}", counted(kit.parts.len(), "drum"), counted(sounds, "sound"))
        }
        Err(why) => why,
    };
    rsx! {
        div { "data-form": "{face.form.id()}", "data-kit-small": "",
            style: "min-width:120px; box-sizing:border-box; padding:10px 12px; border-radius:7px; background:linear-gradient(#222222, #131313); color:#e4e4e4; font-family:Fira Sans, DejaVu Sans, sans-serif;",
            div { style: "font-size:13px; font-weight:600;", "Drum kit" }
            div { style: "margin-top:3px; font-size:11px; color:#8f8f8f;", "{says}" }
        }
    }
}

/// `count` things: `1 drum`, `3 drums`.
fn counted(count: usize, thing: &str) -> String {
    let s = if count == 1 { "" } else { "s" };
    format!("{count} {thing}{s}")
}
