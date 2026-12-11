//! The 3D stage's viewer in each universe's DMX output: Studio routes
//! every patched universe to the viewer's loopback port while a pane shows
//! the stage, and takes it out again leaving the output exactly as it was
//! ([`route`]). The viewer itself is an architect process view
//! (`architect-process-view`; `features/lighting/WIRING.md`, "The 3D stage
//! in Studio's window").

pub mod route;
