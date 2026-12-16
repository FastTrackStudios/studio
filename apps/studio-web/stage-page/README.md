# stage-page

**Web page: the 3D stage.** Current. Not an app of its own; the Ignition tabs hold it in a frame.

The stage as a page (`stage/` beside an app's page), over Drive's lighting files or the made-up library's. It is its own wasm because Bevy and Frame's GPU renderer can't share one binary (the reason is in `src/main.rs`).

- Build: `just web-stage` for Studio; `just web-app-ignition` bundles it beside Ignition's page (`just stage-into <out> <base>` is the recipe both use).
- Used by: `apps/ignition` (its web build) and `apps/studio-web`, which fetch it when the Ignition view opens.
