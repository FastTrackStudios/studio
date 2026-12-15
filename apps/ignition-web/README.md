# ignition-web

**Web build of Ignition.** Current. Served at `ignition.fasttrackstudio.app` (`docs/apps.md`, "Web").

Ignition's live page (Ignition · Looks · FX · Rig over the stage's picture) on the set asked for, else the next one listed, with nothing in front of it; another set is loaded from the foot's set button. A thin `main` that launches `studio-web`'s shell as Ignition with only the Lights pages: no track audio, no DMX out.

- Build: `just web-app-ignition` (output `target/dx/ignition-web/release/web/public`, the stage page from `apps/studio-web/stage-page` beside it in `stage/`).
- Desktop and iOS Ignition: `apps/ignition`.
