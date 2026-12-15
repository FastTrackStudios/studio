---
"session-app" = "patch"
---

`just install-session` installs Session for this person. On a Mac it swaps the signed app into `/Applications/Session.app`, keeping the one before as `Session (previous <v>).app` (`ZIP=` installs a zip built elsewhere). On Linux it puts the release build in `~/.local/share/fasttrackstudio/session/<version>/` with a launcher entry and Session's icon. Both link `~/.local/bin/session`. No system config.
