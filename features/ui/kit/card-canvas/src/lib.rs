//! A Frame canvas the graphics card draws by itself.
//!
//! What moves sixty times a second (a mixer's meters) is mostly boxes, and
//! turning those into paths, and the paths into a picture, costs the window
//! more than a frame at 240 Hz has. Here each box is one instance: the card
//! fills it, smooths its sides and cuts it to its clip. Letters and other
//! shapes are drawn once into an atlas and are an instance each from there.
//!
//! [`Card::picture`] turns what is painted into a [`Picture`], which the
//! caller keeps while nothing in it changes; [`Card::place`] puts pictures
//! where they go this frame; [`Card::draw`] draws them over a texture. A
//! picture says when it holds something the card can't draw as it was asked
//! to ([`Picture::whole`]): that one is the caller's to draw as before.

mod card;
mod drawing;
mod instance;
mod shapes;

pub use card::{Card, Picture};
pub use drawing::Drawing;
