# session

**Shipped app: Session, the coordinator.** Current. The package is `session-app` (the contract crate owns the name `session`). Desktop (`session`) and iOS (`session-ios`, feature `phone`); the web build is this same crate (`dx serve --platform web`, `just web-app-session`).

Setlists, songs, charts, the timeline and its playback, and the show link the other apps follow (Ignition's `--follow-session`). Its `main` is thin: it launches the `studio` library as Session (`studio::launch::Product::Session`) until Session has crates of its own. `session mcp` serves an agent that mixes and edits.

- Build: `APP=session scripts/bundle/macos.sh` (macOS; signs and notarizes), `APP=session scripts/bundle/ios.sh sim|device`. Bundle id `app.fasttrackstudio.session`.
- Install for this person: `just install-session` (`scripts/desktop/install-app.sh`, `APP=session`). On a Mac it swaps the signed app into `/Applications/Session.app` and keeps the one before as `Session (previous <v>).app`; `ZIP=<Session-…-macos-arm64.zip>` installs a zip built elsewhere (airlock), with no checkout. On Linux it installs the release build in `~/.local/share/session-linux/<rev>/` (the commit's short hash) with a launcher entry, the window's libraries on its `LD_LIBRARY_PATH`. Both put `session` on the PATH.
- Record: **+ Track** in the arrangement's tool bar, arm the track (its round button), pick its input under the name (the channel, or **Record from** another device), **Record**, then **Stop recording**. The take lands on the track and its file in the session's folder.
- Docs: `docs/apps.md`, `docs/session/mcp.md`, `docs/devices-and-modes.md`.
