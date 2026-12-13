# studio-connect-ableton

**Shipped tool: a one-file installer.** Current.

The one download a friend runs on the Ableton computer: it puts Studio Link (a Live Control Surface script) into every Live User Library there, so Studio can connect to Live by its address. Live brings its own Python.

- Run: `studio-connect-ableton [--uninstall] [--to <User Library>] [--no-pause]`.
- Build: `just studio-connect-ableton-mac` (Apple silicon and Intel), `just studio-connect-ableton-windows`; the `studio-connect-ableton` workflow builds both.
- Instructions for the friend: `features/session/transport-link/midi-sync/ableton/FRIEND-SETUP.md`.
