//! The 3D stage in a browser: Ignition's tabs on the web draw the venue
//! with `stage-3d` on WebGPU, in a canvas of the page's.
//!
//! - [`files`]: what the stage reads (the venue's documents, the fixture
//!   profiles, the recording), through a [`files::StageReader`]: Drive's
//!   `Studio/Lighting/` tree, or the made-up library's copy beside the page.
//! - [`feed`]: what lights it, written into the stage's universes a frame
//!   at a time: the page's own lighting engine, a remote Studio's frames
//!   over a WebSocket, or the song's show while the set just plays.
//! - [`page`] (wasm32 only): the `Stage` component, the stage started once
//!   a page and its canvas moved into whichever tab shows it.
//! - `ignition` (wasm32 only): Ignition's engine (the desk, the busk, the
//!   effect library's Luau) run in the page, the stage's source once the
//!   holding page presses something.
//!
//! The crate is built into its own page (apps/studio-web/stage-page), which studio-web
//! shows in a frame from one lazy component (`IgnitionStage`): Bevy can't
//! share a wasm with studio-web's Frame views (docs/web.md), and the shell
//! downloads none of this until an Ignition tab opens.

pub mod feed;
pub mod files;
#[cfg(target_arch = "wasm32")]
mod ignition;
#[cfg(target_arch = "wasm32")]
pub mod page;
