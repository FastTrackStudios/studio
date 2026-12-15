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
pub mod library;
mod logic;
mod rig;
mod tablet;

pub use adapter::Live;
pub use tablet::sidebar::{RigHere, RigState};
pub use tablet::{colors, menu, song_stacks, status, tokens};
pub use tablet::{WindowButtons, WindowDrag, drag_window, window_buttons};
pub use tablet::{Around, LiveRef, MainView, PrefsHost, ProgramHost, ViewPrefs, SongSwitch, SignalBrowser, SignalLive, SignalMacros, SignalProfile, SignalSwitches};
