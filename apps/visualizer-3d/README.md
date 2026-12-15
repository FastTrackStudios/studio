# visualizer-3d: the 3D Visualizer

**Sidecar program: the 3D stage viewer.** Current. The stage itself is the `stage-3d` crate; this is the program that runs it.

A window on a venue lit by the DMX frames it is given (sACN or Art-Net), or a still image, or Studio's pane.

- Run: `visualizer-3d --venue <dir>` (`--snapshot out.png`, `--frame <file>` for one frame offline, `--process-view` for the pane).
- Used by: the desktop Studio and Ignition, which start it as a child process. `scripts/bundle/macos.sh` builds it and bundles it beside the app (Session and Signal skip it).
