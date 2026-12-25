# ignition

**Shipped app: Ignition, the lights.** Current. Desktop (`ignition`), iOS (`ignition-ios`, feature `phone`) and the web, one crate: `src/main.rs` launches Studio's library as Ignition natively and studio-web's shell as Ignition in a browser.

- Web, while working on it: `just web-serve-ignition` (`dx serve --platform web` here, the stage's page in `public/stage/`). Its live page on the set asked for, the stage's picture on top, each song's reference recording heard (`?mode=control`: nothing), no DMX out.
- Web build: `just web-app-ignition` (output `target/dx/ignition/release/web/public`, the stage page from `apps/studio-web/stage-page` beside it in `stage/`), served at `ignition.fasttrackstudio.app` (`docs/apps.md`, "Web").

Each song's light show played against its session's timeline, locked to the coordinator (Ableton today, Session later), with the busk, sACN out and the 3D stage. Its `main` is thin: it launches the `studio` library as Ignition (`studio::launch::Product::Ignition`) until Ignition has crates of its own. `ignition mcp` serves an agent that programs shows.

- Build: `APP=ignition scripts/bundle/macos.sh` (macOS; signs and notarizes), `APP=ignition scripts/bundle/ios.sh sim|device`. Bundle id `app.fasttrackstudio.ignition`.
- Docs: `docs/ignition/README.md` (start here), `docs/apps.md`, `docs/agents/lighting-live.md`.
