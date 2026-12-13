# launcher-dev

**Dev tool.** Current.

The Launcher's pages alone, without the engine, for `dx serve` hot reload while the pages are worked on. A press that would open a session or make a project in Studio is printed instead.

- Run: `dx serve` from this folder (it has a `Dioxus.toml`). The library comes from `LAUNCHER_SONGS` and `LAUNCHER_SETLISTS` (else `~/Drive/Studio/Songs` and `Setlists`); `LAUNCHER_PLACE` opens a place (home, sessions, setlists, signal) and `LAUNCHER_NOW_PLAYING` shows the now-playing bar.
- Used by: whoever works on the Launcher's pages; no crate depends on it.
