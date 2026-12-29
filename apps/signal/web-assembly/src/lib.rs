//! Signal in the browser: a live rig (a profile's patches) run in an
//! AudioWorklet, the same DSP the desktop engine runs.
//!
//! ```text
//!  page (main thread)                         AudioWorkletGlobalScope
//!  js/signal_rig.js ──port.postMessage──▶ js/signal_processor.js
//!   getUserMedia (the instrument)              │ WebAssembly: this crate (abi)
//!   fetch the captures/IRs (Drive)             ▼
//!   Signal's screen (LiveRig calls)       rig::WebRig ── signal-engine patches
//!                                               └─ effects: the registry's browser half
//! ```
//!
//! - [`effects`]: studio-engine's registry, the blocks a browser can make,
//!   files from the page ([`effects::Assets`]).
//! - [`rig`]: the patches, run a block at a time.
//! - [`command`]: the control calls as messages (`LiveRig`'s).
//! - `abi` (wasm only): the module's exports, no bindgen.
//!
//! Build: `cargo build -p signal-web --target wasm32-unknown-unknown --profile release`,
//! then `apps/signal/web-assembly/js/` beside the `.wasm` (`scripts/build.sh`).

pub mod command;
pub mod effects;
mod on_disk;
pub mod rig;

#[cfg(target_arch = "wasm32")]
mod abi;

pub use effects::Assets;
pub use rig::WebRig;

#[cfg(test)]
mod tests;
