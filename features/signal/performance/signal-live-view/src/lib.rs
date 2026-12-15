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
pub mod history;
pub mod library;
mod logic;
mod rig;
mod tablet;

pub use adapter::{Live, NewProfile, new_profile};

/// How the FX row chooses a block's face and gives it the block's values:
/// what the faces' inventory and gallery (`apps/signal/tests/blocks.rs`,
/// `faces_gallery.rs`) are written from, so they show what the app does.
#[cfg(not(target_arch = "wasm32"))]
pub mod face_choice {
    pub use crate::tablet::face_binding::{bindings, leaves, machine, to_block, to_block_on};
    pub use crate::tablet::faces::{EditorFace, Pick, Tier, best_tier, editor_face_in};
    pub use crate::tablet::fx_row::{FX_H, face_box, side_w};
}
pub use tablet::audio::{AudioDevice, AudioHere, AudioPanel, LinkState, Live as LiveLink, Practice, RigMode, Verdict, verdict};
pub use tablet::sidebar::{RigHere, RigState};
pub use tablet::{colors, menu, song_stacks, status, tokens};
pub use tablet::{WindowButtons, WindowDrag, drag_window, window_buttons};
pub use tablet::{Around, InitialWindow, LiveRef, MainView, PrefsHost, ProgramHost, ViewPrefs, SongSwitch, SignalBrowser, SignalLive, SignalMacros, SignalProfile, SignalSwitches};
