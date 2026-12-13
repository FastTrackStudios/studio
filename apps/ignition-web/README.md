# ignition-web

**Web build of Ignition.** Current. Served at `ignition.fasttrackstudio.app` (`docs/apps.md`, "Web").

The set's Overview with each song's lighting, opening into Ignition · Looks · FX · Rig over the stage's picture. A thin `main` that launches `studio-web`'s shell as Ignition with only the Lights pages: no track audio, no DMX out.

- Build: `just web-app-ignition` (output `target/dx/ignition-web/release/web/public`, the stage page from `apps/studio-web/stage-page` beside it in `stage/`).
- Desktop and iOS Ignition: `apps/ignition`.
