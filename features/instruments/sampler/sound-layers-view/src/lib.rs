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
use edit::{read, write};
mod kit;
pub use kit::Kit;
mod panel;
mod remote;
pub use remote::{Replies, preview};
mod sounds;
mod stage;
#[cfg(test)]
mod tests;

use std::{future::Future, pin::Pin, rc::Rc};

use dioxus::prelude::*;
use face::{FaceProps, ProcessorFaces};
use face_form::FormFactor;
use sound_layers::{Articulation, Sound};

/// Something that takes a while, told when it's there.
pub type Later<T> = Pin<Box<dyn Future<Output = T>>>;

/// What the kit's screen asks of the app it is in.
pub trait Host {
    /// The drum sounds on this computer.
    fn sounds(&self) -> Later<Result<Vec<Sound>, String>>;
    /// What the sound pack `pack` can play, or why it can't be read.
    fn articulations(&self, pack: String) -> Later<Result<Vec<Articulation>, String>>;
    /// Strike `key` of the kit in `block`, `velocity` hard. It is heard
    /// where the song is heard, and nowhere else.
    fn strike(&self, block: &str, key: u8, velocity: u8, expected: Option<&str>);
    /// Play the kit in `block` as `state` has it, which isn't in the song
    /// yet: a knob is being turned.
    fn hear(&self, block: &str, state: String, action: &sound_layers::Action);
    fn release(&self, _block: &str) {}
    /// The next key is the window's: what was clicked may be gone, and
    /// without this the keys go nowhere until the next click.
    fn give_keys_back(&self);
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
    rsx! { Kit { session: face.session, phone: false } }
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
