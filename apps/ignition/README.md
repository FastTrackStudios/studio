# ignition

**Shipped app: Ignition, the lights.** Current. Desktop (`ignition`) and iOS (`ignition-ios`, feature `phone`); the web build is `apps/ignition-web`.

Each song's light show played against its session's timeline, locked to the coordinator (Ableton today, Session later), with the busk, sACN out and the 3D stage. Its `main` is thin: it launches the `studio` library as Ignition (`studio::launch::Product::Ignition`) until Ignition has crates of its own. `ignition mcp` serves an agent that programs shows.

- Build: `APP=ignition scripts/bundle/macos.sh` (macOS; signs and notarizes), `APP=ignition scripts/bundle/ios.sh sim|device`. Bundle id `app.fasttrackstudio.ignition`.
- Docs: `docs/ignition/README.md` (start here), `docs/apps.md`, `docs/agents/lighting-live.md`.
