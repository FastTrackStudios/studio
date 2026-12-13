# session-web

**Web build of Session.** Current. Served at `session.fasttrackstudio.app` (`docs/apps.md`, "Web").

The set's Overview, Teams, Chart and Lyrics, opening into Session · Mixer · FX · Editor. A thin `main` that launches `studio-web`'s shell as Session, without Ignition's or Signal's pages.

- Build: `just web-app-session` (output `target/dx/session-web/release/web/public`, the web audio engine from `apps/studio-web/engine-assembly` beside it in `engine/`).
- Desktop and iOS Session: `apps/session`.
