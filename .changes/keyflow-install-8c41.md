---
"keyflow-app" = "patch"
---

`just install-keyflow` installs Keyflow for this person, as `just install-session` does Session. On a Mac it swaps the signed app (`APP=keyflow scripts/bundle/macos.sh`) into `/Applications/Keyflow.app`, keeping the one before as `Keyflow (previous <v>).app` (`ZIP=` installs a zip built elsewhere). On Linux it puts the release build in `~/.local/share/keyflow-linux/<rev>/` with a launcher entry and Keyflow's icon. Both link `~/.local/bin/keyflow`. Opened from its icon, Keyflow keeps charts in `Keyflow` in the Documents folder, so New chart and Import work with nothing opened first.
