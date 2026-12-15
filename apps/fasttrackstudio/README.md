# fasttrackstudio

**FastTrackStudio, the organization's hub.** Web first, served at `app.fasttrackstudio.app` (`docs/apps.md`, "FastTrackStudio"); `fasttrackstudio.app` is its landing, a site apart.

- **Setlists** (Home): the sets coming up and those before; a new one with its date and start.
- **A setlist**: its songs in order with each one's key (in the set's key), tempo, notes and segues, songs added from the library; its **Lineup** (who plays what, a new person added on the way); **Send** (a link for each musician: their part's charts and the reference); **Open in…** Session, Signal or Ignition at `https://<app>.fasttrackstudio.app/setlists/<id>`.
- **Play**: a song's reference heard (the web audio engine in Synced, never stems) with its chart and lyrics, the Launcher's Chart.
- **People**: the org's roster, and what each plays.

Everything is the org's files on Drive (`Studio/Setlists`, `Studio/Songs`), read and written through `studio-web`'s library, signed in with fts-auth. With no `config.json` (or `?fixture`) the page shows the made-up library.

A thin `main` that launches `studio-web`'s shell as `App::FastTrackStudio` with its `hub-pages` (the `setlist-planner` crate's pages) and `chart-pages`.

- Build: `just web-app-fasttrackstudio` (output `target/dx/fasttrackstudio/release/web/public`, the engine beside it in `engine/`).
- Serve: infra's `services.web-apps.sites.fasttrackstudio` (`openApp`: `/` is the app, no landing of its own).
- Not yet: desktop and iOS from the same crates; its own assembly (today `studio-web`'s, as the other web apps).
