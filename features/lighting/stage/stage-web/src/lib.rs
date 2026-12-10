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
//!
//! The crate is reached from studio-web only through one lazy component
//! (`IgnitionStage`), so wasm-split puts it, `stage-3d` and Bevy in a chunk
//! of their own, fetched when an Ignition tab first opens.

pub mod feed;
pub mod files;
#[cfg(target_arch = "wasm32")]
pub mod page;
