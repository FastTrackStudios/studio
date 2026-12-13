# signal-web-app

**Web build of Signal.** Current. Served at `signal.fasttrackstudio.app` (`docs/apps.md`, "Web").

The set's Overview with each song's rig, opening into Signal · Switches · Macros · Browser; Load starts the rig in the page's AudioWorklet (the module is `apps/signal/web-assembly`, served at `signal/`). A thin `main` that launches `studio-web`'s shell as Signal with only Signal's pages.

- Build: `just web-app-signal` (output `target/dx/signal-web-app/release/web/public`).
- Desktop and iOS Signal: `apps/signal`.
