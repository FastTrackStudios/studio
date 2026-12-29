//! Signal Live: the bass rig on stage, as a screen. Old Signal's tablet
//! Perform screen on a live rig: the sidebar with the profile, the block
//! view (old Signal's routing grid) with the picked block's face, the
//! footswitches, the tuner, the macro bar and the preset browser.
//!
//! It knows the rig only through the contract's services
//! (`signal_performance::LiveRig`, `RigFiles`, `FootController`), handed
//! to it in a [`Live`]; an assembly wires them (`studio-engine`), and an
//! app puts [`SignalLive`] in a window or a panel.

mod adapter;
pub mod follow;
pub mod history;
mod keys_back;
pub mod library;
mod logic;
mod rig;
mod tablet;

pub use adapter::{EditScope, Live, NewProfile, SongOverridesNow, new_profile};
pub use keys_back::KeysBack;

/// The box the FX row draws a block's face in: what the faces' gallery
/// (`apps/signal/tests/blocks/gallery.rs`) draws each face at, so it shows
/// what the app does. Which face, and its bindings: `block-faces`.
#[cfg(not(target_arch = "wasm32"))]
pub mod face_choice {
    pub use crate::tablet::fx_row::{FX_FOLD_BELOW, FX_H, FX_HEADER_H, face_box, face_box_in, folds, fx_h, side_w, upright};
}
pub use tablet::audio::{AudioDevice, AudioHere, AudioPanel, LinkState, Live as LiveLink, Practice, RigMode, Verdict, verdict};
pub use tablet::sidebar::{RigHere, RigState};
pub use tablet::{colors, menu, song_stacks, status, tokens};
// The foot bar and its buttons: Session's window has one too.
#[cfg(not(target_arch = "wasm32"))]
pub use tablet::use_block_faces;
pub use tablet::{
    Around, AskFile, FileAsked, InitialWindow, LiveRef, MainView, PrefsHost, ProgramHost, SignalBrowser, SignalKept, SignalLive,
    SignalMacros, SignalProfile, SignalSwitches, SongSwitch, ViewPrefs,
};
pub use tablet::{FootBar, FootButton, WindowButtons, WindowDrag, drag_window, window_buttons};

/// How much of the window's top is over the rig's page (the family
/// window's title strip), points: given as a context by who mounts it.
#[derive(Clone, Copy)]
pub struct StripAbove(pub dioxus::prelude::Signal<f64>);

/// What the player has open on the rig's page, kept while the page is made
/// again on another rig: given as a context by who mounts it.
#[derive(Clone, Copy)]
pub struct PageOpen {
    pub(crate) sidebar: dioxus::prelude::Signal<bool>,
    pub(crate) macros: dioxus::prelude::Signal<bool>,
    /// The sidebar's tab: Profile 1, Setlist 2.
    pub(crate) side: dioxus::prelude::Signal<u32>,
    /// Whether a set was open, which brings its tab up when one opens.
    pub(crate) set_open: dioxus::prelude::Signal<bool>,
    /// Whether they were fitted to the window yet.
    pub(crate) fitted: dioxus::prelude::Signal<bool>,
}

impl PageOpen {
    /// As a page first opens: the sidebar and the macros up.
    #[must_use]
    #[allow(clippy::new_without_default)] // Only where a component runs.
    pub fn new() -> Self {
        Self {
            sidebar: dioxus::prelude::Signal::new(true),
            macros: dioxus::prelude::Signal::new(true),
            side: dioxus::prelude::Signal::new(1),
            set_open: dioxus::prelude::Signal::new(false),
            fitted: dioxus::prelude::Signal::new(false),
        }
    }
}

/// Panic for whatever else sounds beside the rig on screen (another tab's
/// rig, kept playing). Given as a context by who plays them.
#[derive(Clone, Copy)]
pub struct AlsoPanic(pub dioxus::prelude::Callback<()>);

/// The rig's page while it's on screen: what the window gives the keyboard
/// to, so the page's keys are heard with nothing in it pressed first. Given
/// as a context by who mounts it; the page fills it.
#[derive(Clone, Copy)]
pub struct PageGround(pub dioxus::prelude::Signal<Option<std::rc::Rc<dioxus::prelude::MountedData>>>);
