# session

**Shipped app: Session, the coordinator.** Current. The package is `session-app` (the contract crate owns the name `session`). Desktop (`session`) and iOS (`session-ios`, feature `phone`); the web build is `apps/session-web`.

Setlists, songs, charts, the timeline and its playback, and the show link the other apps follow (Ignition's `--follow-session`). Its `main` is thin: it launches the `studio` library as Session (`studio::launch::Product::Session`) until Session has crates of its own. `session mcp` serves an agent that mixes and edits.

- Build: `APP=session scripts/bundle/macos.sh` (macOS; signs and notarizes), `APP=session scripts/bundle/ios.sh sim|device`. Bundle id `app.fasttrackstudio.session`.
- Docs: `docs/apps.md`, `docs/session/mcp.md`, `docs/devices-and-modes.md`.
