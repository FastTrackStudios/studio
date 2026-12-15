# signal-web-app

**Web build of Signal.** Current. Served at `signal.fasttrackstudio.app` (`docs/apps.md`, "Web").

Opens straight into the rig (`/`, `/home`, `/rig`): Signal's whole screen with the factory Worship rig, no sign-in. The sidebar picks where the sound is made (`docs/web.md`, "Signal"):

- **Practice · this browser**: the rig in the page's AudioWorklet (`apps/signal/web-assembly`, served at `signal/`, the factory's profile and captures at `signal/factory/`), with the input device and channel, the output, and the measured round trip.
- **Live · Signal app**: the controls of Signal running natively as a Remote device, over its gateway (`wss://`).

A set, a tab or a share link in the address opens the set's Overview, as before. A thin `main` that launches `studio-web`'s shell as Signal with only Signal's pages.

- Build: `just web-app-signal` (output `target/dx/signal-web-app/release/web/public`).
- Desktop and iOS Signal: `apps/signal`.
