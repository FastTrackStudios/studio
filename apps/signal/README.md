# signal

**Shipped app: Signal, the rig.** Current. The package is `signal-app`. Desktop (`signal`) and iOS (`signal-ios`, feature `phone`); the web build is this crate too (`dx serve --platform web`, `just web-app-signal`; studio-web's shell launched as Signal).

A set's songs and their rigs, shown in Signal's view (Signal · Switches · Macros · Browser). It runs standalone, as the show's Signal device following Session, or as a controller of that device. With no show to follow, Play plays the set's song beside the rig (`src/song_player.rs`: Session's engine on its own thread, into a ring the card's callback adds). The screens are `features/signal/app/signal-pages`; the desktop wiring is `apps/signal/desktop-assembly`. `signal mcp` and `signal do <action>` serve agents.

- Also here: `clap/` (Signal as a CLAP plug-in, what Session loads; [`clap/README.md`](clap/README.md)), `factory/` (the shipped block library, see `docs/signal/factory.md`) and `plans/` (a show's rig as data, `docs/signal/plans.md`).
- Build: `APP=signal scripts/bundle/macos.sh` (macOS; signs and notarizes), `APP=signal scripts/bundle/ios.sh sim|device`. Bundle id `app.fasttrackstudio.signal`.
- Docs: `docs/signal/mcp.md`, `docs/apps.md`.
