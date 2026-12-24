//! A window with no screen, for any view's tests: a Dioxus root laid out
//! and drawn by Blitz on the CPU as the app's window draws it (inner HTML
//! parsed, custom widgets painted: the pages Frame paints), sent real
//! pointer, key and wheel events through Blitz's own event driver, and read
//! back as a structural tree and as pixels.
//!
//! ```ignore
//! let mut window = Headless::new(VirtualDom::new(App), (1280, 800), 0.0);
//! let fader = window.middle("[data-strip][data-track-name=Bass] [data-control=fader]").unwrap();
//! window.down(fader, 10.0);
//! window.move_to((fader.0, fader.1 - 40.0), true, 20.0);
//! window.up((fader.0, fader.1 - 40.0), 30.0);
//! assert_snapshot("mixer", &window.tree().snapshot());
//! ```
//!
//! - [`Headless`]: the window, on the caller's clock (nothing reads wall time).
//! - [`Tree`]: what it shows, found by attribute selectors ([`find_in`]).
//! - [`assert_snapshot`], [`assert_pixels`]: held to `tests/snapshots/`.

mod snapshot;
mod tree;
mod window;

/// The keys held with an event ([`Headless::hold`]).
pub use blitz_traits::events::Modifiers;
pub use snapshot::{assert_pixels, assert_snapshot, diff, write_png};
pub use tree::{Element, Tree, compound, find_in, find_matching, matches, with_anchors};
pub use window::{At, FrameCost, Headless, Picture, missing_glyphs, tree_of};
