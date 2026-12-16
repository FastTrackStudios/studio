# studio-web

**Web shell for every app, and Studio's own web build.** Current.

A library with `launch(Product)`: the Launcher's pages (Home, setlists, Overview, Teams, Chart, Lyrics, the tab sets) read from Drive, with each app's pages behind a feature. `apps/session` (for wasm32) is a thin binary over it, and `apps/ignition` and `apps/signal` launch it on the web; its own binary is Studio, with every page, served at `/studio/`.

- Build: `just bundle-web` (Studio, wasm-split); `dx serve -p studio-web` while working on it.
- Docs: `docs/web.md` (what it reads and how it's served), `docs/apps.md` ("Web", "Deploying").
