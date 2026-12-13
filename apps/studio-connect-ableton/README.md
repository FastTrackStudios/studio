# studio-connect-ableton

**Shipped tool: a one-file installer.** Current.

The one download a friend runs on the Ableton computer: it puts Studio Link (a Live Control Surface script) into every Live User Library there, so Studio can connect to Live by its address. Live brings its own Python.

- Run: `studio-connect-ableton [--uninstall] [--to <User Library>] [--no-pause]`.
- Build: `just studio-connect-ableton-mac` (Apple silicon and Intel), `just studio-connect-ableton-windows`; the `studio-connect-ableton` workflow builds both.
- The Mac's installer: `just studio-connect-ableton-dmg` → `target/studio-connect-ableton/Studio-Connect-Ableton.dmg`: the universal program inside a double-clickable "Install Studio Link" app (AppleScript, no Terminal) and a "Read me.txt", signed with the Developer ID in the `fts-build` keychain, notarized and stapled, so the friend opens it with no Gatekeeper step. Needs the Developer ID and `~/.appstoreconnect/config.env`: airlock. There, one macOS bundle at a time: run it in the persistent `wt/studio-build` checkout at the pushed commit, inside `studio-bundle`'s lock (`lockf -k <checkout>/target/.build.lock`). `NOTARIZE=0` signs only. From battleship, `scripts/desktop/connect-ableton-dmg-airlock.sh [<pushed commit>]` does all of that on airlock behind that lock, verifies it with `spctl -a -vv -t install` and `stapler validate`, and drops a copy on voyager's Desktop for AirDrop.
- Ports: Studio Link takes the first free of UDP 9001, 47201, 47202, 47203 and says which in Live's status bar and Log.txt; `studio connect-ableton <host>` and `studio find-ableton` try all four.
- Instructions for the friend: `features/session/transport-link/midi-sync/ableton/FRIEND-SETUP.md`.
